//! Track browser: configurable columns, sorting, search, selection, drag to playlists,
//! context menu and the track information editor.

use eframe::egui::{self, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use rekordcraft_core::export::ExportRequest;
use rekordcraft_core::library::Track;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::HashMap;

use crate::{format_bpm, format_time, theme, App, Confirm, DragTracks, View};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Col {
    Index,
    Color,
    /// Small colour waveform, as rekordbox's Preview column.
    Preview,
    Artwork,
    Title,
    Artist,
    Album,
    Genre,
    Label,
    Remixer,
    Bpm,
    Key,
    Time,
    Rating,
    Comment,
    Year,
    Bitrate,
    FileType,
    DateAdded,
    MyTag,
    /// The artwork list's "short info": title over artist, BPM and key (not in the column menu).
    Info,
}

impl Col {
    pub const ALL: [Col; 20] = [
        Col::Index,
        Col::Color,
        Col::Preview,
        Col::Artwork,
        Col::Title,
        Col::Artist,
        Col::Album,
        Col::Genre,
        Col::Label,
        Col::Remixer,
        Col::Bpm,
        Col::Comment,
        Col::Rating,
        Col::Time,
        Col::Key,
        Col::Year,
        Col::Bitrate,
        Col::FileType,
        Col::DateAdded,
        Col::MyTag,
    ];

    pub fn default_set() -> Vec<Col> {
        vec![Col::Preview, Col::Artwork, Col::Title, Col::Artist, Col::Bpm, Col::Comment, Col::Rating, Col::Time, Col::Key, Col::DateAdded]
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Col::Index => "#",
            Col::Color => "",
            Col::Preview => "Preview",
            Col::Artwork => "Artwork",
            Col::Title => "Track Title",
            Col::Artist => "Artist",
            Col::Album => "Album",
            Col::Genre => "Genre",
            Col::Label => "Label",
            Col::Remixer => "Remixer",
            Col::Bpm => "BPM",
            Col::Key => "Key",
            Col::Time => "Time",
            Col::Rating => "Rating",
            Col::Comment => "Comments",
            Col::Year => "Year",
            Col::Bitrate => "Bitrate",
            Col::FileType => "Type",
            Col::DateAdded => "Date Added",
            Col::MyTag => "My Tag",
            Col::Info => "Short Info",
        }
    }

    /// Whether Auto-fit can change the width (fixed-width columns keep theirs).
    fn fits(self) -> bool {
        !matches!(self, Col::Index | Col::Color | Col::Preview | Col::Rating | Col::Artwork)
    }

    fn menu_name(self) -> &'static str {
        match self {
            Col::Color => "Color",
            Col::FileType => "File Type",
            c => c.name(),
        }
    }

    /// The rekordbox column (`browseSetting.xml` id) this one is.
    pub fn from_rekordbox(id: u32) -> Option<Col> {
        use rekordcraft_core::rbbrowse::id;
        Some(match id {
            id::NUMBER => Col::Index,
            id::COLOR => Col::Color,
            id::PREVIEW => Col::Preview,
            id::ARTWORK => Col::Artwork,
            id::TITLE => Col::Title,
            id::ARTIST => Col::Artist,
            id::ALBUM => Col::Album,
            id::GENRE => Col::Genre,
            id::LABEL => Col::Label,
            id::REMIXER => Col::Remixer,
            id::BPM => Col::Bpm,
            id::KEY => Col::Key,
            id::TIME => Col::Time,
            id::RATING => Col::Rating,
            id::COMMENT => Col::Comment,
            id::YEAR => Col::Year,
            id::BITRATE => Col::Bitrate,
            id::FILE_TYPE => Col::FileType,
            id::DATE_ADDED => Col::DateAdded,
            _ => return None,
        })
    }

    /// The column at a width taken from rekordbox, else at its own.
    pub(crate) fn column_at(self, width: Option<f32>) -> Column {
        match (self, width) {
            (Col::Index | Col::Color | Col::Preview | Col::Rating, Some(w)) => Column::exact(w),
            (_, Some(w)) => Column::initial(w).at_least(20.0).clip(true),
            (c, None) => c.column(),
        }
    }

    pub(crate) fn column(self) -> Column {
        match self {
            Col::Index => Column::exact(36.0),
            Col::Color => Column::exact(10.0),
            Col::Preview => Column::exact(150.0),
            Col::Artwork => Column::initial(56.0).at_least(18.0),
            Col::Title => Column::initial(260.0).at_least(80.0).clip(true),
            Col::Artist | Col::Album => Column::initial(170.0).at_least(50.0).clip(true),
            Col::Comment => Column::initial(180.0).at_least(50.0).clip(true),
            Col::Genre | Col::Label | Col::Remixer => Column::initial(110.0).at_least(40.0).clip(true),
            Col::Bpm => Column::initial(56.0).at_least(40.0),
            Col::Key => Column::initial(46.0).at_least(30.0),
            Col::Time => Column::initial(50.0).at_least(36.0),
            Col::Rating => Column::exact(84.0),
            Col::Year => Column::initial(44.0).at_least(30.0),
            Col::Bitrate => Column::initial(64.0).at_least(40.0),
            Col::FileType => Column::initial(46.0).at_least(30.0),
            Col::DateAdded => Column::initial(88.0).at_least(50.0),
            Col::MyTag => Column::initial(160.0).at_least(50.0).clip(true),
            Col::Info => Column::initial(140.0).at_least(60.0).clip(true),
        }
    }

    pub(crate) fn text(self, t: &Track, app: &App) -> String {
        match self {
            Col::Index | Col::Color | Col::Rating | Col::Preview | Col::Artwork | Col::Info => String::new(),
            Col::Title => t.display_title(),
            Col::Artist => t.artist.clone(),
            Col::Album => t.album.clone(),
            Col::Genre => t.genre.clone(),
            Col::Label => t.label.clone(),
            Col::Remixer => t.remixer.clone(),
            Col::Bpm => format_bpm(t.bpm),
            Col::Key => app.key_display(&t.key),
            Col::Time => format_time(t.duration_s),
            Col::Comment => t.comment.clone(),
            Col::Year => if t.year > 0 { t.year.to_string() } else { String::new() },
            Col::Bitrate => if t.bitrate > 0 { format!("{} kbps", t.bitrate) } else { String::new() },
            Col::FileType => rekordcraft_core::library::extension(&t.path).to_uppercase(),
            Col::DateAdded => t.date_added.clone(),
            Col::MyTag => t.tags.iter().filter_map(|g| app.lib.tag_name(*g)).collect::<Vec<_>>().join(", "),
        }
    }

    pub(crate) fn compare(self, a: &Track, b: &Track) -> Ordering {
        let s = |x: &str, y: &str| x.to_lowercase().cmp(&y.to_lowercase());
        match self {
            Col::Index => Ordering::Equal,
            Col::Color => a.color.cmp(&b.color),
            Col::Preview => Ordering::Equal,
            Col::Artwork => a.has_artwork.cmp(&b.has_artwork),
            Col::Title => s(&a.display_title(), &b.display_title()),
            Col::Artist => s(&a.artist, &b.artist),
            Col::Album => s(&a.album, &b.album),
            Col::Genre => s(&a.genre, &b.genre),
            Col::Label => s(&a.label, &b.label),
            Col::Remixer => s(&a.remixer, &b.remixer),
            Col::Bpm => a.bpm.total_cmp(&b.bpm),
            Col::Key => key_order(&a.key).cmp(&key_order(&b.key)),
            Col::Time => a.duration_s.total_cmp(&b.duration_s),
            Col::Rating => a.rating.cmp(&b.rating),
            Col::Comment => s(&a.comment, &b.comment),
            Col::Year => a.year.cmp(&b.year),
            Col::Bitrate => a.bitrate.cmp(&b.bitrate),
            Col::FileType => s(&rekordcraft_core::library::extension(&a.path), &rekordcraft_core::library::extension(&b.path)),
            Col::DateAdded => a.date_added.cmp(&b.date_added),
            Col::MyTag => a.tags.len().cmp(&b.tags.len()),
            Col::Info => s(&a.display_title(), &b.display_title()),
        }
    }

    pub(crate) fn right_aligned(self) -> bool {
        matches!(self, Col::Index | Col::Bpm | Col::Time | Col::Year | Col::Bitrate)
    }
}

/// Camelot number and letter (`8A` → (8, 'A')).
fn camelot_num(key: &str) -> Option<(u8, char)> {
    let c = rekordcraft_core::key::camelot(key);
    // `camelot` returns an unknown name as it is, which may end in a multi-byte char.
    let l = c.chars().last()?;
    let n = &c[..c.len() - l.len_utf8()];
    Some((n.parse().ok()?, l))
}

/// Keys that mix with the loaded track: the same number or a neighbour on the Camelot wheel,
/// either letter (what rekordbox lights green in the Key column).
fn keys_match(a: (u8, char), b: (u8, char)) -> bool {
    let d = (i16::from(a.0) - i16::from(b.0)).rem_euclid(12);
    d == 0 || d == 1 || d == 11
}

/// Height of a track row and of the header, as dense as rekordbox's list.
pub(crate) const ROW_H: f32 = 16.0;
/// Row height of the artwork list (rekordbox's second view button).
const TALL_ROW_H: f32 = 40.0;

/// The artwork list's columns, as rekordbox shows them.
const ARTWORK_COLS: [Col; 9] = [Col::Index, Col::Preview, Col::Artwork, Col::Info, Col::Album, Col::Genre, Col::Rating, Col::Time, Col::DateAdded];

/// rekordbox's grey column header with a separator on the right.
/// The pictures of the four view buttons of the browser header.
#[derive(Clone, Copy)]
enum ViewIcon {
    /// Track list: a table of lines.
    List,
    /// Artwork list: bullets with lines.
    ArtList,
    /// Category Filter: three columns.
    Category,
    /// Track Filter: a narrow bar beside a block.
    Filter,
}

/// A view toggle of the browser header: a small square with a grey outline, blue when on.
fn view_icon(ui: &mut egui::Ui, icon: ViewIcon, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(19.0, 19.0), Sense::click());
    let p = ui.painter();
    let stroke = if on { egui::Color32::from_rgb(0x14, 0x73, 0xe9) } else if resp.hovered() { egui::Color32::from_gray(0x90) } else { egui::Color32::from_gray(0x64) };
    p.rect_filled(r, 2.0, egui::Color32::from_gray(0x14));
    p.rect_stroke(r, 2.0, egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    let w = egui::Color32::WHITE;
    let c = r.center();
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| egui::Rect::from_min_max(c + egui::vec2(x0, y0), c + egui::vec2(x1, y1));
    match icon {
        ViewIcon::List => {
            p.rect_stroke(rect(-5.5, -5.5, 5.5, 5.5), 0.0, egui::Stroke::new(1.0, w), egui::StrokeKind::Inside);
            for k in 0..4 {
                let y = -3.0 + k as f32 * 2.2;
                p.line_segment([c + egui::vec2(-3.5, y), c + egui::vec2(3.5, y)], egui::Stroke::new(1.0, w));
            }
        }
        ViewIcon::ArtList => {
            for k in 0..3 {
                let y = -4.5 + k as f32 * 3.9;
                p.rect_filled(rect(-5.0, y, -3.0, y + 2.2), 0.0, w);
                p.rect_filled(rect(-2.0, y, 5.0, y + 2.2), 0.0, w);
            }
        }
        ViewIcon::Category => {
            p.rect_filled(rect(-6.0, -6.0, 6.0, 6.0), 0.0, w);
            for x in [-2.6f32, 1.4] {
                p.rect_filled(rect(x, -4.5, x + 1.2, 4.5), 0.0, egui::Color32::from_gray(0x14));
            }
        }
        ViewIcon::Filter => {
            p.rect_filled(rect(-6.0, -6.0, 6.0, 6.0), 0.0, w);
            p.rect_filled(rect(-4.5, -4.5, -2.5, 4.5), 0.0, egui::Color32::from_gray(0x14));
        }
    }
    resp
}

pub(crate) fn header_cell_bg(ui: &mut egui::Ui) {
    let r = ui.max_rect().expand2(egui::vec2(4.0, 0.0));
    ui.painter().rect_filled(r, 0.0, theme::HEADER);
    ui.painter().line_segment([r.right_top(), r.right_bottom()], egui::Stroke::new(1.0, egui::Color32::from_gray(0x14)));
}

/// The Preview column: the track's waveform in the player's colour mode.
pub(crate) fn list_thumb(ui: &mut egui::Ui, t: &[u8], color: crate::waveform::WaveColor) {
    crate::waveform::list_thumb(ui.painter(), preview_wave_rect(ui.max_rect()), t, color);
}

/// Alphabet Search: a pause this long (seconds) starts a new search.
const ALPHA_PAUSE_S: f64 = 1.0;

/// Room at the left of a Preview cell for the stop button, kept free in every row (as in
/// rekordbox), so the waveform never moves.
const PREVIEW_GUTTER: f32 = 22.0;

/// Where the waveform sits in a Preview cell.
pub(crate) fn preview_wave_rect(cell: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_max(egui::pos2(cell.left() + PREVIEW_GUTTER, cell.top() + 1.5), egui::pos2(cell.right() - 3.0, cell.bottom() - 1.5))
}

/// What kind of track a row is, for the header funnel's filter (rekordbox's track
/// attributes). Streaming and cloud tracks never occur here, but the list keeps their places.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Attribute {
    SoundCloud,
    Beatport,
    Tidal,
    Spotify,
    AppleMusic,
    Inflyte,
    Dropbox,
    GoogleDrive,
    Sampler,
    Video,
    LinkFile,
    Karaoke,
    Edited,
    #[allow(clippy::enum_variant_names)] // rekordbox's "No Attribute"
    NoAttribute,
}

impl Attribute {
    pub const ALL: [Attribute; 14] = [
        Attribute::SoundCloud,
        Attribute::Beatport,
        Attribute::Tidal,
        Attribute::Spotify,
        Attribute::AppleMusic,
        Attribute::Inflyte,
        Attribute::Dropbox,
        Attribute::GoogleDrive,
        Attribute::Sampler,
        Attribute::Video,
        Attribute::LinkFile,
        Attribute::Karaoke,
        Attribute::Edited,
        Attribute::NoAttribute,
    ];

    fn label(self) -> &'static str {
        match self {
            Attribute::SoundCloud => "SoundCloud",
            Attribute::Beatport => "Beatport",
            Attribute::Tidal => "Tidal",
            Attribute::Spotify => "Spotify",
            Attribute::AppleMusic => "Apple Music",
            Attribute::Inflyte => "Inflyte",
            Attribute::Dropbox => "Dropbox",
            Attribute::GoogleDrive => "Google Drive",
            Attribute::Sampler => "Sampler",
            Attribute::Video => "Video",
            Attribute::LinkFile => "LINK file",
            Attribute::Karaoke => "Karaoke File",
            Attribute::Edited => "Edited Tracks",
            Attribute::NoAttribute => "No Attribute",
        }
    }

    /// The attribute of a track in this library: video files, or none.
    fn of(t: &Track) -> Attribute {
        let ext = t.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if matches!(ext.as_str(), "mp4" | "m4v" | "mov" | "avi" | "mkv" | "mpg" | "mpeg" | "webm") {
            Attribute::Video
        } else {
            Attribute::NoAttribute
        }
    }
}

/// rekordbox's green for a track loaded in a Performance deck (its title and deck number).
const LOADED_GREEN: egui::Color32 = egui::Color32::from_rgb(0x6c, 0xe0, 0x4a);

/// The status column, as rekordbox's: ? for a file that isn't there, ★ once analysed, then
/// CUE for a track with cues — or ▶ for the track in the deck, ♪ for the one previewing.
/// rekordbox's Track Type mark in the list's first column.
fn track_type_mark(t: rekordcraft_core::library::TrackType) -> Option<&'static str> {
    use rekordcraft_core::library::TrackType;
    match t {
        TrackType::Normal => None,
        TrackType::OneShot => Some("→"),
        TrackType::Loop => Some("↩"),
    }
}

fn status_marks(ui: &mut egui::Ui, t: &rekordcraft_core::library::Track, in_deck: bool, perf_deck: Option<u8>, previewing: bool, missing: bool) {
    let r = ui.max_rect();
    let p = ui.painter();
    let grey = egui::Color32::from_gray(0x96);
    let cy = r.center().y;
    // As rekordbox marks them: ★ analysed, ?★ no analysis data yet. (A missing file is marked
    // on its title.)
    p.text(egui::pos2(r.left() + 9.0, cy), egui::Align2::LEFT_CENTER, "★", egui::FontId::proportional(10.0), egui::Color32::WHITE);
    if !t.analyzed {
        p.text(egui::pos2(r.left() + 2.0, cy), egui::Align2::LEFT_CENTER, "?", theme::bold(11.0), grey);
    }
    let x = r.left() + 19.0;
    if let Some(n) = perf_deck {
        // Performance mode, as rekordbox: the number of the deck the track is in, green.
        p.text(egui::pos2(x + 3.0, cy), egui::Align2::LEFT_CENTER, n.to_string(), theme::bold(10.0), LOADED_GREEN);
    } else if in_deck {
        p.text(egui::pos2(x, cy), egui::Align2::LEFT_CENTER, "▶", egui::FontId::proportional(9.0), grey);
    } else if previewing {
        p.text(egui::pos2(x, cy), egui::Align2::LEFT_CENTER, "♪", egui::FontId::proportional(10.0), egui::Color32::WHITE);
    } else if !t.cues.is_empty() {
        // Clipped by the column, as rekordbox's CUE mark is.
        p.with_clip_rect(r).text(egui::pos2(x, cy), egui::Align2::LEFT_CENTER, "CUE", egui::FontId::proportional(8.5), grey);
    }
    let resp = ui.interact(r, ui.scope_id().with(("status", t.id)), Sense::hover());
    // rekordbox's own tooltip lines.
    let mut tip = Vec::new();
    if missing {
        tip.push("File not found");
    }
    tip.push(if t.analyzed {
        "Collection Radar/Streaming Radar Analyzed"
    } else {
        "Collection Radar/Streaming Radar cannot be used because there is no analysis data. Right-click the track and click [Add New Analysis Data]."
    });
    if !t.cues.is_empty() {
        tip.push("Hot Cue/Memory Cue set");
    }
    if in_deck {
        tip.push("Now playing");
    }
    resp.on_hover_ui(|ui| {
        ui.set_max_width(320.0);
        ui.label(tip.join("\n"));
    });
}

/// Where the preview should play from.
#[derive(Clone, Copy, Debug)]
pub enum PreviewAt {
    /// A point of the waveform, 0–1 of the track.
    Fraction(f32),
    /// A time in seconds (a hot cue).
    Seconds(f64),
}

/// Listening controls over a Preview cell: a click or drag plays the track from that point
/// (as in rekordbox), a hot cue marker plays from the cue, the ■ at the left stops it. `state`
/// is (position 0–1, playing) when this row's track is in the preview player. Returns
/// Some(Some(at)) to play, Some(None) to stop.
/// Cue markers over a Preview cell's waveform `r`: hot cues as a small lettered tag over the
/// upper half (hot loops also get a bar along the bottom), memory cues as a red triangle at the
/// top. Returns the hot cue tags, for hovering and clicking.
pub(crate) fn cue_markers<'a>(p: &egui::Painter, cell: egui::Rect, r: egui::Rect, cues: &'a [rekordcraft_core::anlz::Cue], duration_s: f32) -> Vec<(egui::Rect, &'a rekordcraft_core::anlz::Cue)> {
    let mut markers: Vec<(egui::Rect, &rekordcraft_core::anlz::Cue)> = Vec::new();
    if duration_s > 0.0 {
        let x_of = |ms: u32| r.left() + (ms as f32 / 1000.0 / duration_s).clamp(0.0, 1.0) * r.width();
        for c in cues.iter().filter(|c| c.hot_cue == 0) {
            let x = x_of(c.time_ms);
            let y = cell.top() + 1.0;
            p.add(egui::Shape::convex_polygon(
                vec![egui::pos2(x - 2.5, y), egui::pos2(x + 2.5, y), egui::pos2(x, y + 3.5)],
                egui::Color32::from_rgb(0xe8, 0x20, 0x20),
                egui::Stroke::NONE,
            ));
        }
        let mut hot: Vec<&rekordcraft_core::anlz::Cue> = cues.iter().filter(|c| c.hot_cue > 0).collect();
        hot.sort_by_key(|c| c.hot_cue);
        let side = (cell.height() * 0.42).clamp(6.0, 9.0);
        for c in hot {
            let color = crate::waveform::hot_cue_color(c.hot_cue);
            let x = x_of(c.time_ms);
            if let Some(end) = c.loop_end_ms {
                let bar = egui::Rect::from_min_max(egui::pos2(x, r.bottom() - 1.5), egui::pos2(x_of(end).max(x + 2.0), r.bottom()));
                p.rect_filled(bar, 0.0, color);
            }
            let tag = egui::Rect::from_min_size(egui::pos2(x.min(r.right() - side), cell.center().y - side * 0.85), egui::vec2(side, side));
            p.rect_filled(tag, 0.5, color);
            let letter = char::from(b'A' + (c.hot_cue - 1).min(25) as u8).to_string();
            p.text(tag.center(), egui::Align2::CENTER_CENTER, letter, egui::FontId::proportional(side - 0.5), egui::Color32::BLACK);
            markers.push((tag.expand(1.5), c));
        }
    }
    markers
}

fn preview_cell(ui: &mut egui::Ui, id: u32, state: Option<(f32, bool)>, cues: &[rekordcraft_core::anlz::Cue], duration_s: f32) -> Option<Option<PreviewAt>> {
    let cell = ui.max_rect();
    let r = preview_wave_rect(cell);
    let resp = ui.interact(cell, ui.scope_id().with(("preview", id)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    // The stop button in the gutter at the left: a ring with a square, while this row plays.
    let stop = egui::Rect::from_center_size(egui::pos2(cell.left() + PREVIEW_GUTTER / 2.0, cell.center().y), egui::vec2(PREVIEW_GUTTER, cell.height()));
    if state.is_some_and(|s| s.1) {
        let c = stop.center();
        let rad = (cell.height() / 2.0 - 2.5).clamp(4.0, 7.0);
        let hot = resp.hover_pos().is_some_and(|h| stop.contains(h));
        let col = if hot { egui::Color32::WHITE } else { egui::Color32::from_gray(0x9a) };
        p.circle_stroke(c, rad, egui::Stroke::new(1.3, col));
        p.rect_filled(egui::Rect::from_center_size(c, egui::vec2(rad * 0.75, rad * 0.75)), 0.5, col);
    }
    let markers = cue_markers(p, cell, r, cues, duration_s);
    // The playhead: a light green bar.
    if let Some((pos, _)) = state {
        let x = r.left() + pos.clamp(0.0, 1.0) * r.width();
        p.rect_filled(egui::Rect::from_center_size(egui::pos2(x, r.center().y), egui::vec2(2.0, r.height())), 0.0, egui::Color32::from_rgb(0xa8, 0xf0, 0x9c));
    }
    let hovered = resp.hover_pos().and_then(|h| markers.iter().rev().find(|(m, _)| m.contains(h)).map(|(_, c)| *c));
    let resp = match hovered {
        Some(c) => {
            let letter = char::from(b'A' + (c.hot_cue - 1).min(25) as u8);
            let mut tip = format!("Hot cue {letter} · {}", format_cue_time(c.time_ms));
            if !c.comment.is_empty() {
                tip.push_str(&format!(" · {}", c.comment));
            }
            resp.on_hover_text(tip)
        }
        None => resp,
    };
    let at = resp.interact_pointer_pos()?;
    if !(resp.clicked() || resp.drag_started() || resp.dragged()) {
        return None;
    }
    if resp.clicked() || resp.drag_started() {
        if let Some((_, c)) = markers.iter().rev().find(|(m, _)| m.contains(at)) {
            return Some(Some(PreviewAt::Seconds(f64::from(c.time_ms) / 1000.0)));
        }
    }
    if stop.contains(at) {
        // The gutter only stops; it never starts playback.
        return (state.is_some_and(|s| s.1) && resp.clicked()).then_some(None);
    }
    Some(Some(PreviewAt::Fraction(((at.x - r.left()) / r.width()).clamp(0.0, 1.0))))
}

fn format_cue_time(ms: u32) -> String {
    format!("{}:{:02}.{}", ms / 60_000, ms / 1000 % 60, ms / 100 % 10)
}

/// Keys sort in Camelot order (1A, 1B, 2A, …), unknown keys last.
fn key_order(key: &str) -> (u8, u8, String) {
    let c = rekordcraft_core::key::camelot(key);
    let (n, l) = c.split_at(c.len().saturating_sub(1));
    match n.parse::<u8>() {
        Ok(n) => (n, if l == "A" { 0 } else { 1 }, String::new()),
        Err(_) => (99, 0, key.to_string()),
    }
}

/// A cell of the track list being edited in place, as rekordbox lets one: with the track
/// selected, one click on one of its cells and the cell's text can be typed over.
pub struct InlineEdit {
    pub id: u32,
    pub col: Col,
    pub text: String,
    focused: bool,
    /// When the click that opened it came (a second press soon after is a double-click).
    opened: f64,
    /// Finished: kept (`Some(true)`) or dropped.
    done: Option<bool>,
}

impl Col {
    /// The columns that can be edited in place.
    pub(crate) fn editable(self) -> bool {
        matches!(self, Col::Title | Col::Artist | Col::Album | Col::Genre | Col::Label | Col::Remixer | Col::Comment | Col::Year | Col::Key | Col::Bpm)
    }
}

/// A second press this soon after the click that opened a cell makes the two a double-click:
/// the edit is dropped and the track loads, as a double-click does.
const DOUBLE_CLICK_S: f64 = 0.3;

/// The panels rekordbox's right-hand strip opens beside the track list, one at a time.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Side {
    MyTag,
    Related,
    Info,
}

/// Track information being edited in the Info window.
#[derive(Clone)]
pub struct TrackEdit {
    ids: Vec<u32>,
    title: String,
    artist: String,
    album: String,
    genre: String,
    label: String,
    remixer: String,
    composer: String,
    key: String,
    comment: String,
    year: String,
    rating: u8,
    color: u8,
    /// Field changed in multi-track mode (only those are applied).
    touched: Vec<&'static str>,
}

/// Where a track list in the opened palette bar drops and removes tracks.
#[derive(Clone, Copy)]
enum MiniTarget {
    TagList,
    Playlist(u32),
}

pub(crate) enum RowAction {
    Click { id: u32, cmd: bool, shift: bool },
    Load(u32),
    /// Load into deck 1 or 2 (2 PLAYER layout).
    LoadTo(u8, u32),
    Analyze,
    AddTo(u32),
    /// Hot cues of the selection into a bank list (None = a new one).
    AddToBank(Option<u32>),
    NewPlaylistWithSelection,
    SetColor(u8),
    SetRating(u32, u8),
    /// Listen to a track from a point of its Preview waveform (0–1), or stop.
    Preview(u32, Option<PreviewAt>),
    /// Listen from the artwork's play button, only while the pointer stays on it.
    ArtPreview(u32, PreviewAt),
    SetRatingSelected(u8),
    SetTrackType(rekordcraft_core::library::TrackType),
    Tag(u32, bool),
    /// Add the selection to the Tag List (true) or take it out.
    TagList(bool),
    Info,
    Export(std::path::PathBuf),
    Reveal,
    /// Point a track at another file.
    Relocate(u32),
    RemoveFromPlaylist,
    RemoveFromCollection,
    Reorder { before: Option<u32>, ids: Vec<u32> },
}

fn tracks_for_ids<'a>(tracks: &'a [Track], ids: &[u32]) -> Vec<&'a Track> {
    if ids.len() <= 1 {
        return ids.iter().filter_map(|id| tracks.iter().find(|t| t.id == *id)).collect();
    }
    let mut by_id = HashMap::with_capacity(tracks.len());
    for track in tracks {
        by_id.entry(track.id).or_insert(track);
    }
    ids.iter().filter_map(|id| by_id.get(id).copied()).collect()
}

fn prepare_preview(players: [&crate::audio::Player; 2], live: bool) -> bool {
    // Preview shares the master output. Never interrupt a Performance deck.
    if live {
        return false;
    }
    for player in players {
        player.set_playing(false);
    }
    true
}

#[test]
fn alphabet_search_takes_letters_only_while_the_list_has_the_keyboard() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = crate::App::test_app();
    let none = egui::Modifiers::NONE;
    assert!(!app.alpha_takes(egui::Key::C, none), "the list was not clicked: C is CUE");
    app.list_focus = true;
    app.prefs.mode = crate::perform::Mode::Performance;
    assert!(!app.alpha_takes(egui::Key::C, none), "no Alphabet Search in PERFORMANCE");
    app.prefs.mode = crate::perform::Mode::Export;
    assert!(app.alpha_takes(egui::Key::C, none) && app.alpha_takes(egui::Key::C, egui::Modifiers::SHIFT));
    assert!(app.alpha_takes(egui::Key::Num2, none));
    assert!(!app.alpha_takes(egui::Key::O, egui::Modifiers::COMMAND), "⌘O stays Import");
    assert!(!app.alpha_takes(egui::Key::Space, none) && !app.alpha_takes(egui::Key::ArrowDown, none));
    // Loading a track (a double-click in the list) gives the keyboard back to the player.
    app.load_into_deck(1);
    assert!(!app.alpha_takes(egui::Key::C, none), "C right after loading is CUE");
}

#[test]
fn preview_keeps_live_decks_playing() {
    use crate::audio::{init_offline, Player};
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    init_offline();
    let a = Player::deck(1);
    let b = Player::deck(2);
    a.controls().play.publish(1.0);
    let started = prepare_preview([&a, &b], true);
    assert!(a.is_playing());
    assert!(!started);
    assert!(prepare_preview([&a, &b], false));
    assert!(!a.is_playing());
}

impl App {
    /// The preview player's track, position (0–1) and whether it plays.
    fn preview_state(&self) -> Option<(u32, f32, bool)> {
        let id = self.preview.track_id?;
        let d = self.preview.duration_s();
        let pos = match self.preview_start {
            Some(PreviewAt::Fraction(f)) => f,
            Some(PreviewAt::Seconds(s)) if self.lib.track(id).is_some_and(|t| t.duration_s > 0.0) => {
                (s / f64::from(self.lib.track(id).unwrap().duration_s)) as f32
            }
            _ if d > 0.0 => (self.preview.position_s() / d) as f32,
            _ => 0.0,
        };
        Some((id, pos, self.preview.is_playing() || self.preview_start.is_some()))
    }

    /// Play a track from a point of the Preview column (0–1), or stop the preview. The deck
    /// pauses while previewing.
    pub fn preview_track(&mut self, id: u32, at: Option<PreviewAt>) {
        let Some(at) = at else {
            self.preview.set_playing(false);
            self.preview_start = None;
            return;
        };
        if !prepare_preview([&self.player, &self.other_player], self.live_deck_playing()) {
            self.status = "Preview shares the master output. Stop the playing decks first.".into();
            return;
        }
        if self.preview.track_id == Some(id) && self.preview.is_ready() {
            self.preview.seek(self.preview_seconds(at));
            self.preview.set_playing(true);
            return;
        }
        let Some(path) = self.lib.track(id).map(|t| t.path.clone()) else { return };
        self.preview.load(id, path, self.ctx.clone());
        self.preview_start = Some(at);
    }

    pub(crate) fn load_preview(&mut self, id: u32, play: bool) {
        if play {
            self.preview_track(id, Some(PreviewAt::Fraction(0.0)));
        } else if let Some(t) = self.lib.track(id) {
            self.preview_start = None;
            self.preview.load(id, t.path.clone(), self.ctx.clone());
        }
    }

    fn preview_seconds(&self, at: PreviewAt) -> f64 {
        match at {
            PreviewAt::Fraction(f) => f64::from(f) * self.preview.duration_s(),
            PreviewAt::Seconds(s) => s,
        }
    }

    fn live_deck_playing(&self) -> bool {
        self.performance() && self.perf.decks.iter().any(|d| d.player.is_playing())
    }

    /// Start a decoded preview, and stop it when the deck starts playing.
    pub fn poll_preview(&mut self) {
        if let Some(e) = self.preview.poll() {
            self.status = format!("Could not play the preview: {e}");
            self.preview_start = None;
        }
        if (self.preview_start.is_some() || self.preview.is_playing()) && self.live_deck_playing() {
            self.preview_start = None;
            self.preview.set_playing(false);
            return;
        }
        if let Some(at) = self.preview_start {
            if self.preview.is_ready() {
                self.preview_start = None;
                self.preview.seek(self.preview_seconds(at));
                self.preview.set_playing(true);
            }
        }
        if (self.player.is_playing() || self.other_player.is_playing()) && self.preview.is_playing() {
            self.preview.set_playing(false);
        }
    }
}

/// The fields the search box looks in (its ▾ menu).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchFields {
    pub title: bool,
    pub artist: bool,
    pub album: bool,
    pub genre: bool,
    pub label: bool,
    pub remixer: bool,
    pub comment: bool,
    pub key: bool,
}

impl Default for SearchFields {
    fn default() -> Self {
        SearchFields { title: true, artist: true, album: true, genre: true, label: true, remixer: true, comment: true, key: true }
    }
}

impl SearchFields {
    fn matches(&self, app: &App, t: &Track, q: &str) -> bool {
        let fields = [
            (self.title, t.display_title()),
            (self.artist, t.artist.clone()),
            (self.album, t.album.clone()),
            (self.genre, t.genre.clone()),
            (self.label, t.label.clone()),
            (self.remixer, t.remixer.clone()),
            (self.comment, t.comment.clone()),
        ];
        fields.iter().any(|(on, f)| *on && f.to_lowercase().contains(q))
            || (self.key && !t.key.is_empty() && app.key_display(&t.key).to_lowercase() == q)
    }

    fn menu(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        ui.label(RichText::new("Search in").color(theme::DIM));
        for (on, name) in [
            (&mut self.title, "Title"),
            (&mut self.artist, "Artist"),
            (&mut self.album, "Album"),
            (&mut self.genre, "Genre"),
            (&mut self.label, "Label"),
            (&mut self.remixer, "Remixer"),
            (&mut self.comment, "Comments"),
            (&mut self.key, "Key"),
        ] {
            changed |= ui.checkbox(on, name).changed();
        }
        ui.separator();
        if ui.button("All fields").clicked() {
            *self = SearchFields::default();
            changed = true;
        }
        changed
    }
}

pub const COLOR_NAMES: [&str; 8] = ["Pink", "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple"];

impl App {
    /// Track ids shown for the current view, filtered and sorted.
    /// Track ids of the current view (playlist, history, folder…) before any filter.
    pub(crate) fn view_ids(&self) -> Vec<u32> {
        match &self.view {
            View::Playlist(pid) => self
                .lib
                .playlists
                .iter()
                .find(|p| p.id == *pid)
                .map(|p| {
                    if p.is_folder {
                        let mut v = Vec::new();
                        for sub in self.lib.playlists_under(p.id) {
                            if let Some(s) = self.lib.playlists.iter().find(|x| x.id == sub) {
                                for id in &s.track_ids {
                                    if !v.contains(id) {
                                        v.push(*id);
                                    }
                                }
                            }
                        }
                        v
                    } else if let Some(ed) = self.smart_edit.as_ref().filter(|e| e.pid == p.id) {
                        // While its conditions are being edited the list shows what they pick.
                        ed.rules.evaluate(&self.lib)
                    } else {
                        p.track_ids.clone()
                    }
                })
                .unwrap_or_default(),
            View::History(hid) => {
                let mut seen = std::collections::HashSet::new();
                self.lib
                    .history
                    .iter()
                    .find(|h| h.id == *hid)
                    .map(|h| h.track_ids.iter().copied().filter(|id| seen.insert(*id)).collect())
                    .unwrap_or_default()
            }
            View::Category(c, Some(v)) => self.lib.tracks.iter().filter(|t| c.value(t) == *v).map(|t| t.id).collect(),
            View::Folder(dir) => self.lib.tracks.iter().filter(|t| t.path.parent() == Some(dir.as_path())).map(|t| t.id).collect(),
            View::TagList => self.prefs.tag_list.iter().copied().filter(|id| self.lib.track(*id).is_some()).collect(),
            View::Missing => self.lib.tracks.iter().filter(|t| self.missing.contains(&t.id)).map(|t| t.id).collect(),
            View::Duplicates => self.dupes.iter().flatten().copied().filter(|id| self.lib.track(*id).is_some()).collect(),
            _ => self.lib.tracks.iter().map(|t| t.id).collect(),
        }
    }

    /// Track ids shown for the current view, filtered and sorted.
    pub(crate) fn visible_tracks(&self) -> Vec<u32> {
        self.visible_track_rows().into_iter().map(|t| t.id).collect()
    }

    /// Tracks shown for the current view, after filtering and sorting.
    pub(crate) fn visible_track_rows(&self) -> Vec<&Track> {
        let ids = self.view_ids();
        let q = self.search.trim().to_lowercase();
        let tag_filter = &self.tag_filter;
        let master_bpm = self.master_bpm();
        let category = self.prefs.category_filter.then_some(&self.category);
        let track_filter = self.prefs.track_filter.then_some(&self.filter);
        let mut rows: Vec<&Track> = tracks_for_ids(&self.lib.tracks, &ids)
            .into_iter()
            .filter(|t| tag_filter.iter().all(|g| t.tags.contains(g)))
            .filter(|t| !self.prefs.hidden_attrs.contains(&Attribute::of(t)))
            .filter(|t| category.is_none_or(|c| c.keeps(t)))
            .filter(|t| track_filter.is_none_or(|f| f.keeps(t, master_bpm)))
            .filter(|t| q.is_empty() || self.prefs.search_fields.matches(self, t, &q))
            .collect();
        let (col, asc) = self.sort;
        if col != Col::Index {
            rows.sort_by(|a, b| col.compare(a, b));
        }
        if !asc {
            rows.reverse();
        }
        rows
    }

    /// The search box at the right of the browser header, as rekordbox draws it: a black field
    /// with a magnifier, a ▾ that picks the fields, the hint, and ⊗ to clear.
    fn search_box(&mut self, ui: &mut egui::Ui) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(210.0, 20.0), Sense::hover());
        ui.painter().rect_filled(rect, 2.0, egui::Color32::from_gray(0x0a));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(6.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.label(RichText::new("🔍").size(12.0).color(theme::DIM));
        let opts = egui::Button::new(RichText::new("▾").size(10.0).color(theme::DIM)).frame(false);
        let mut fields = self.prefs.search_fields;
        let mut changed = false;
        egui::containers::menu::MenuButton::from_button(opts).ui(ui, |ui| changed = fields.menu(ui));
        if changed {
            self.prefs.search_fields = fields;
            self.save_prefs();
        }
        let clear_w = if self.search.is_empty() { 0.0 } else { 16.0 };
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text(RichText::new("Search within this track list").color(egui::Color32::from_gray(0x70)))
                .frame(egui::Frame::NONE)
                .font(egui::FontId::proportional(11.5))
                .desired_width(ui.available_width() - clear_w),
        );
        let ctrl_f = self.has_keys() && std::mem::take(&mut self.focus_search);
        if ctrl_f || (self.has_keys() && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F))) {
            r.request_focus();
        }
        if !self.search.is_empty() && ui.add(egui::Button::new(RichText::new("⊗").size(12.0).color(theme::DIM)).frame(false)).on_hover_text("Clear").clicked() {
            self.search.clear();
        }
    }

    fn view_title(&self) -> String {
        match &self.view {
            View::Collection => "All Tracks".into(),
            View::Category(c, None) => c.name().into(),
            View::Category(_, Some(v)) if v.is_empty() => "(none)".into(),
            View::Category(_, Some(v)) => v.clone(),
            View::Playlist(pid) => self.lib.playlists.iter().find(|p| p.id == *pid).map(|p| p.name.clone()).unwrap_or_default(),
            View::History(hid) => self.lib.history.iter().find(|h| h.id == *hid).map(|h| h.name.clone()).unwrap_or_default(),
            View::Device(d) => d.display().to_string(),
            View::Folder(d) => d.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| d.display().to_string()),
            View::TagList => "Tag List".into(),
            View::Bank(b) => self.lib.hot_cue_banks.iter().find(|x| x.id == *b).map(|x| x.name.clone()).unwrap_or_default(),
            View::Missing => "Missing files".into(),
            View::Duplicates => "Duplicates".into(),
            View::AppleMusic(_) => "Apple Music".into(),
        }
    }

    pub(crate) fn current_playlist(&self) -> Option<u32> {
        match self.view {
            View::Playlist(pid) => self.lib.playlists.iter().find(|p| p.id == pid && p.editable()).map(|p| p.id),
            _ => None,
        }
    }

    pub fn browser(&mut self, ui: &mut egui::Ui) {
        let rows = self.visible_tracks();
        let playlist = self.current_playlist();

        if self.prefs.show_palette && !self.in_sub {
            self.palette_area(ui);
            ui.add_space(3.0);
        }
        // Header: view name, counts, search box.
        ui.horizontal(|ui| {
            ui.set_height(22.0);
            ui.add_space(6.0);
            // As rekordbox: the view's name in a dark box, with ⇅ at its right end.
            let title = format!("{}  ({} tracks)", self.view_title(), rows.len());
            let tw = ui.fonts_mut(|f| f.layout_no_wrap(title.clone(), egui::FontId::proportional(14.5), theme::TEXT).size().x);
            let (bx, bresp) = ui.allocate_exact_size(egui::vec2((tw + 60.0).max(280.0), 22.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(bx, 0.0, egui::Color32::from_gray(0x12));
            p.rect_stroke(bx, 0.0, egui::Stroke::new(1.0, egui::Color32::from_gray(0x2c)), egui::StrokeKind::Inside);
            p.text(egui::pos2(bx.left() + 6.0, bx.center().y), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(14.5), theme::TEXT);
            let ac = egui::pos2(bx.right() - 22.0, bx.center().y);
            let st = egui::Stroke::new(1.3, egui::Color32::from_gray(0x80));
            for d in [-1.0f32, 1.0] {
                let tip = ac + egui::vec2(0.0, 7.0 * d);
                p.line_segment([tip, tip + egui::vec2(-4.0, -4.0 * d)], st);
                p.line_segment([tip, tip + egui::vec2(4.0, -4.0 * d)], st);
            }
            if bresp.hovered() && ui.rect_contains_pointer(egui::Rect::from_center_size(ac, egui::vec2(16.0, 20.0))) {
                bresp.on_hover_text("not ready yet");
            }
            if let Some(pid) = self.smart_view() {
                if self.smart_edit.is_none() && !self.in_sub && ui.small_button("⚙ Edit conditions").clicked() {
                    self.open_smart_editor(pid, false);
                }
            }
            if let View::Folder(dir) = &self.view {
                let new = new_files_in(dir, &self.lib);
                if !new.is_empty() && ui.button(format!("Import {} new file(s)", new.len())).clicked() {
                    self.import(new);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // As rekordbox, from the right: the search box, the palette and artwork toggles,
                // the list view, then PLAYER A.
                ui.add_space(12.0);
                self.search_box(ui);
                ui.add_space(30.0);
                if view_icon(ui, ViewIcon::Filter, self.prefs.track_filter).on_hover_text("Show/hide Track Filter").clicked() {
                    self.prefs.track_filter = !self.prefs.track_filter;
                    self.save_prefs();
                }
                ui.add_space(19.0);
                if view_icon(ui, ViewIcon::Category, self.prefs.category_filter)
                    .on_hover_text("Category Filter:\nSearch tracks by category (Genre/Artist/Album).")
                    .clicked()
                {
                    self.prefs.category_filter = !self.prefs.category_filter;
                    self.save_prefs();
                }
                ui.add_space(36.0);
                if view_icon(ui, ViewIcon::ArtList, self.prefs.artwork_view).on_hover_text("Show the entire artwork").clicked() {
                    self.prefs.artwork_view = true;
                    self.save_prefs();
                }
                ui.add_space(18.0);
                if view_icon(ui, ViewIcon::List, !self.prefs.artwork_view).on_hover_text("Track list").clicked() {
                    self.prefs.artwork_view = false;
                    self.save_prefs();
                }
                ui.add_space(20.0);
                self.player_target(ui);
            });
        });
        ui.add_space(4.0);
        if !self.in_sub && self.smart_edit.as_ref().is_some_and(|e| self.view == View::Playlist(e.pid)) {
            self.smart_panel(ui);
            ui.add_space(4.0);
        }
        if self.prefs.my_tag_panel && !self.in_sub {
            self.my_tag_panel(ui, &rows);
            ui.add_space(4.0);
        } else if !self.tag_filter.is_empty() {
            ui.horizontal(|ui| {
                let names: Vec<&str> = self.tag_filter.iter().filter_map(|g| self.lib.tag_name(*g)).collect();
                ui.label(RichText::new(format!("Filtered by My Tag: {}", names.join(" + "))).color(theme::ACCENT));
                if ui.small_button("✕ Clear").clicked() {
                    self.tag_filter.clear();
                }
            });
        }

        // Category Filter and Track Filter, above the list.
        if (self.prefs.category_filter || self.prefs.track_filter) && !self.in_sub {
            let view_ids = self.view_ids();
            if self.prefs.category_filter {
                self.category_panel(ui, &view_ids);
            }
            if self.prefs.track_filter {
                self.track_filter_panel(ui, &view_ids);
            }
            ui.add_space(2.0);
        }

        let mut actions: Vec<RowAction> = Vec::new();
        // A click in the list gives it the keyboard (Alphabet Search); one elsewhere takes it.
        let list_rect = ui.available_rect_before_wrap();
        if let Some(at) = ui.input(|i| i.pointer.primary_pressed().then(|| i.pointer.interact_pos()).flatten()) {
            self.list_focus = list_rect.contains(at);
        }
        self.keyboard(ui, &rows, playlist, &mut actions);
        self.alphabet_search(ui, &rows, &mut actions);

        // The artwork list: taller rows with a large cover and the short info.
        let tall = self.prefs.artwork_view;
        let row_h = if tall { TALL_ROW_H } else { ROW_H + self.prefs.settings.line_spacing.round() };
        let cols = if tall { ARTWORK_COLS.to_vec() } else { self.prefs.columns.clone() };
        let mut col_menu: Option<ColMenu> = None;
        let fit = self.col_fit.take();
        if fit.is_some() {
            ui.ctx().request_repaint();
        }
        // Header cells, for dragging a column to a new place as in rekordbox.
        let mut header_rects: Vec<(Col, egui::Rect, egui::Id)> = Vec::new();
        // Header cells only sense clicks, so egui calls a press that moved and came back up a
        // click: remember where the press began, and sort only when the pointer stayed there.
        let press_key = egui::Id::unique(("hdr-press", self.in_sub));
        let (press_now, pointer_now) = ui.input(|i| (i.pointer.press_origin(), i.pointer.interact_pos()));
        if let Some(o) = press_now {
            ui.ctx().data_mut(|d| d.insert_temp(press_key, o));
        }
        let press_was: Option<egui::Pos2> = ui.ctx().data(|d| d.get_temp(press_key));
        let pointer_moved = press_was.zip(pointer_now).is_some_and(|(a, b)| a.distance(b) > 6.0);
        let mut sort_by: Option<Col> = None;
        let deck_id = self.deck.track_id;
        // Performance mode: the deck each loaded track is in (the first, if in several).
        let perf_decks: Vec<(u8, u32)> = if self.performance() {
            (0..if self.perf_four() { 4usize } else { 2 }).filter_map(|k| self.perf.decks.get(k).and_then(|d| d.track).map(|id| (k as u8 + 1, id))).collect()
        } else {
            Vec::new()
        };
        let can_reorder = playlist.is_some() && self.sort == (Col::Index, true) && self.search.is_empty();
        // Traffic Light: keys that mix with the chosen player's track are lit green.
        let deck_key = self.traffic_track().and_then(|t| camelot_num(&t.key));
        let missing_art = std::cell::RefCell::new(Vec::<u32>::new());
        let missing_thumb = std::cell::RefCell::new(Vec::<u32>::new());
        // The row whose artwork the pointer is on this frame.
        let art_hover = std::cell::Cell::new(None::<u32>);
        let preview = self.preview_state();
        let attrs_on = !self.prefs.hidden_attrs.is_empty();
        let mut funnel_at: Option<egui::Pos2> = None;
        let scroll_row = self.list_scroll.take();
        let scroll_top = std::cell::RefCell::new(std::mem::take(&mut self.list_scroll_top));
        let inline = std::cell::RefCell::new(self.inline_edit.take());
        let pending = std::cell::Cell::new(self.inline_pending);
        let now = ui.ctx().input(|i| i.time);
        let draw_inline = |ui: &mut egui::Ui, id: u32, c: Col| -> bool {
            let mut st = inline.borrow_mut();
            let Some(ie) = st.as_mut().filter(|e| e.id == id && e.col == c) else { return false };
            let te = ui.add(egui::TextEdit::singleline(&mut ie.text).desired_width(f32::INFINITY));
            if !ie.focused {
                te.request_focus();
                ie.focused = true;
            } else if te.lost_focus() {
                ie.done = Some(!ui.input(|i| i.key_pressed(egui::Key::Escape)));
            }
            true
        };
        let this = &*self;
        // The columns can be wider than the panel: scroll sideways, as in rekordbox.
        // Even rows on near black; the table stripes the odd ones.
        ui.painter().rect_filled(ui.available_rect_before_wrap(), 0.0, theme::ROW_EVEN);
        egui::ScrollArea::horizontal().id_salt("tracks_h").auto_shrink([false, false]).show(ui, |ui| {
            // The list's text: size and weight from Preferences › View.
            let st = &this.prefs.settings;
            let font = if st.list_bold { theme::bold(st.list_font) } else { egui::FontId::proportional(st.list_font) };
            ui.style_mut().text_styles.insert(egui::TextStyle::Body, font);
            ui.spacing_mut().item_spacing.y = 0.0;
            // The widths belong to an order of columns: a new order starts from the defaults.
            let order_key: Vec<u8> = cols.iter().map(|c| *c as u8).collect();
            let mut table = TableBuilder::new(ui)
                .id_salt(("tracks", order_key, self.prefs.layout_gen))
                .striped(true)
                .resizable(true)
                .sense(Sense::click_and_drag())
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .min_scrolled_height(0.0);
            // Keyboard selection stays in view; centred with Preferences › View › "Show the
            // selected track in the center".
            if let Some(r) = scroll_row {
                let align = if std::mem::take(&mut *scroll_top.borrow_mut()) { Some(egui::Align::TOP) } else { st.selected_center.then_some(egui::Align::Center) };
                table = table.scroll_to_row(r, align);
            }
            // rekordbox's two narrow first columns: the filter funnel (empty on the rows), then
            // the track's status marks.
            table = table.column(Column::exact(24.0));
            table = table.column(Column::exact(38.0));
            for c in &cols {
                table = table.column(match c {
                    Col::Artwork if tall => Column::exact(TALL_ROW_H),
                    c if c.fits() && fit.is_some_and(|f| f.is_none_or(|f| f == *c)) => c.column().auto_size_this_frame(true),
                    c => c.column_at(self.prefs.column_widths.iter().find(|w| w.0 == *c).map(|w| w.1)),
                });
            }
            table = table.column(Column::remainder());
            table
                .header(ROW_H, |mut header| {
                    header.col(|ui| {
                        header_cell_bg(ui);
                        if let Some(r) = filter_button(ui, attrs_on) {
                            funnel_at = Some(r.left_bottom());
                        }
                    });
                    header.col(header_cell_bg);
                    for c in &cols {
                        let (_, resp) = header.col(|ui| {
                            header_cell_bg(ui);
                            // The column the list is sorted by is blue, with a thin ↑ or ↓
                            // at the cell's right, as rekordbox's.
                            let sorted = this.sort.0 == *c;
                            ui.label(RichText::new(c.name()).color(if sorted { theme::ACCENT } else { theme::HEADER_TEXT }).size(14.0));
                            if sorted && *c != Col::Index {
                                let r = ui.max_rect();
                                ui.painter().text(egui::pos2(r.right() - 8.0, r.center().y), egui::Align2::RIGHT_CENTER, if this.sort.1 { "↑" } else { "↓" }, egui::FontId::proportional(14.0), theme::ACCENT);
                            }
                        });
                        if resp.clicked() && !pointer_moved {
                            sort_by = Some(*c);
                        }
                        header_rects.push((*c, resp.rect, resp.id));
                        if !tall {
                            resp.context_menu(|ui| column_menu(ui, &cols, Some(*c), this.sort.0, &mut col_menu));
                        }
                    }
                    let (_, resp) = header.col(header_cell_bg);
                    if !tall {
                        resp.context_menu(|ui| column_menu(ui, &cols, None, this.sort.0, &mut col_menu));
                    }
                })
                .body(|body| {
                    body.rows(row_h, rows.len(), |mut row| {
                        let i = row.index();
                        let id = rows[i];
                        let Some(t) = this.lib.track(id) else { return };
                        row.set_selected(this.selection.contains(&id));
                        // A sample's Track Type, in rekordbox's first column: → Oneshot, ↩ Loop.
                        row.col(|ui| {
                            if let Some(mark) = track_type_mark(t.track_type) {
                                let r = ui.max_rect();
                                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, mark, egui::FontId::proportional(11.0), egui::Color32::from_gray(0x96));
                            }
                        });
                        let in_perf = perf_decks.iter().find(|d| d.1 == id).map(|d| d.0);
                        row.col(|ui| status_marks(ui, t, Some(id) == deck_id, in_perf, preview.is_some_and(|p| p.0 == id && p.2), this.missing.contains(&id)));
                        let mut row_cells: Vec<(Col, egui::Rect)> = Vec::new();
                        for c in &cols {
                            // The whole cell (what the cell's content used can be narrower).
                            let cell_r = std::cell::Cell::new(egui::Rect::NOTHING);
                            row.col(|ui| {
                                cell_r.set(ui.max_rect());
                                if draw_inline(ui, id, *c) {
                                    return;
                                }
                                match c {
                                Col::Index => {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if Some(id) == deck_id {
                                            ui.label(RichText::new("▶").color(theme::ACCENT));
                                        } else {
                                            ui.label(RichText::new((i + 1).to_string()).color(theme::DIM).size(14.0));
                                        }
                                    });
                                }
                                Col::Color => {
                                    let r = ui.max_rect();
                                    let bar = egui::Rect::from_center_size(r.center(), egui::vec2(4.0, r.height() - 6.0));
                                    ui.painter().rect_filled(bar, 1.0, theme::track_color(t.color));
                                }
                                Col::Preview => {
                                    // The cell is black, as rekordbox draws it on every row.
                                    ui.painter().rect_filled(ui.max_rect().expand2(egui::vec2(4.0, 0.0)), 0.0, egui::Color32::BLACK);
                                    match this.thumbs.get(id) {
                                        Some(th) => list_thumb(ui, &th, this.prefs.wave_color()),
                                        None if t.analyzed => missing_thumb.borrow_mut().push(id),
                                        None => {}
                                    }
                                    let here = preview.filter(|p| p.0 == id);
                                    if let Some(a) = preview_cell(ui, id, here.map(|p| (p.1, p.2)), if this.prefs.settings.preview_cue_markers { &t.cues } else { &[] }, t.duration_s) {
                                        actions.push(RowAction::Preview(id, a));
                                    }
                                }
                                Col::Artwork => {
                                    match this.artwork.get(&id) {
                                        Some(Some(tex)) => {
                                            // The cover fills the cell, cropped to its shape, as in rekordbox.
                                            let r = ui.max_rect();
                                            let aspect = r.width() / r.height().max(1.0);
                                            let h = (1.0 / aspect).min(1.0);
                                            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.5 - h / 2.0), egui::pos2(1.0, 0.5 + h / 2.0));
                                            ui.painter().image(tex.id(), r, uv, egui::Color32::WHITE);
                                        }
                                        Some(None) => {}
                                        None if t.has_artwork => missing_art.borrow_mut().push(id),
                                        None => {}
                                    }
                                    // Hovered: a play button that previews the track; on the
                                    // track already previewing, a skip-ahead button.
                                    let here = preview.filter(|p| p.0 == id && p.2);
                                    if ui.rect_contains_pointer(ui.max_rect()) {
                                        art_hover.set(Some(id));
                                    }
                                    if let Some(a) = artwork_button(ui, id, here.map(|p| p.1)) {
                                        actions.push(RowAction::ArtPreview(id, a));
                                    }
                                }
                                Col::Key if deck_key.is_some() && camelot_num(&t.key).is_some_and(|k| keys_match(k, deck_key.unwrap())) => {
                                    let r = ui.max_rect();
                                    ui.painter().rect_filled(r, 0.0, theme::KEY_MATCH);
                                    ui.label(RichText::new(c.text(t, this)).color(egui::Color32::BLACK));
                                }
                                Col::Info => {
                                    // Title, then artist, BPM and key on a second line.
                                    let r = ui.max_rect().shrink2(egui::vec2(3.0, 2.0));
                                    let p = ui.painter().with_clip_rect(r);
                                    p.text(egui::pos2(r.left(), r.center().y - 1.0), egui::Align2::LEFT_BOTTOM, t.display_title(), egui::FontId::proportional(14.5), theme::TEXT);
                                    let mut x = r.left();
                                    let y = r.center().y + 1.0;
                                    if !t.artist.is_empty() {
                                        let g = p.layout_no_wrap(t.artist.clone(), egui::FontId::proportional(13.0), theme::TEXT);
                                        let w = g.size().x.min(r.width() * 0.25);
                                        p.with_clip_rect(egui::Rect::from_min_max(egui::pos2(x, r.top()), egui::pos2(x + w, r.bottom()))).galley(egui::pos2(x, y), g, theme::TEXT);
                                        x += w + 6.0;
                                    }
                                    let rest = format!("{}  {}", format_bpm(t.bpm), this.key_display(&t.key));
                                    p.text(egui::pos2(x, y), egui::Align2::LEFT_TOP, rest, egui::FontId::proportional(13.0), theme::TEXT);
                                }
                                Col::Rating => {
                                    if let Some(n) = stars(ui, t.rating, in_perf.map(|_| LOADED_GREEN)) {
                                        actions.push(RowAction::SetRating(id, if n == t.rating { 0 } else { n }));
                                    }
                                }
                                Col::Title if this.missing.contains(&id) => {
                                    ui.label(RichText::new(format!("⚠ {}", c.text(t, this))).color(egui::Color32::from_rgb(0xe0, 0x60, 0x50)))
                                        .on_hover_text(format!("File not found: {}\nRight-click → Relocate…, or EXPORT ▾ → Relocate missing files", t.path.display()));
                                }
                                Col::Title if !t.analyzed => {
                                    ui.label(c.text(t, this));
                                    ui.label(RichText::new("•").color(theme::DIM)).on_hover_text("Not analyzed yet");
                                }
                                // A track loaded on a deck: its texts green, as rekordbox's
                                // (the key keeps its own colour).
                                _ if in_perf.is_some() && *c != Col::Key => {
                                    let text = RichText::new(c.text(t, this)).color(LOADED_GREEN);
                                    if c.right_aligned() {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.label(text);
                                        });
                                    } else {
                                        ui.label(text);
                                    }
                                }
                                Col::Title | Col::Artist if st.highlight_played && this.played.contains(&id) => {
                                    ui.label(RichText::new(c.text(t, this)).color(theme::PLAYED)).on_hover_text("Played in this session");
                                }
                                _ => {
                                    let text = c.text(t, this);
                                    if c.right_aligned() {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.label(text);
                                        });
                                    } else {
                                        ui.label(text);
                                    }
                                }
                            }});
                            row_cells.push((*c, cell_r.get()));
                        }
                        row.col(|_| {});
                        let resp = row.response();
                        if can_reorder && resp.dnd_hover_payload::<DragTracks>().is_some() {
                            row.set_overline(true);
                        }
                        if let Some(p) = resp.dnd_release_payload::<DragTracks>() {
                            if can_reorder {
                                actions.push(RowAction::Reorder { before: Some(id), ids: p.0.clone() });
                            }
                        }
                        if resp.drag_started() {
                            let ids: Vec<u32> = if this.selection.contains(&id) {
                                rows.iter().filter(|r| this.selection.contains(r)).copied().collect()
                            } else {
                                vec![id]
                            };
                            if !this.selection.contains(&id) {
                                actions.push(RowAction::Click { id, cmd: false, shift: false });
                            }
                            resp.dnd_set_drag_payload(DragTracks(ids));
                        }
                        if resp.dragged() {
                            let n = egui::DragAndDrop::payload::<DragTracks>(&resp.ctx).map(|p| p.0.len()).unwrap_or(1);
                            let label = if n == 1 { t.display_title() } else { format!("{n} tracks") };
                            egui::Tooltip::always_open(resp.ctx.clone(), resp.layer_id, resp.id.with("drag"), egui::PopupAnchor::Pointer)
                                .show(|ui| ui.label(label));
                        }
                        if resp.double_clicked() {
                            pending.set(None);
                            actions.push(RowAction::Load(id));
                        } else if resp.clicked() {
                            let m = resp.ctx.input(|i| i.modifiers);
                            // One click on a cell of the track already selected (alone) opens it
                            // for editing, as rekordbox does, once a double-click is ruled out.
                            let only = this.selection.len() == 1 && this.selection.contains(&id);
                            let at = resp.interact_pointer_pos();
                            let cell = at.and_then(|p| row_cells.iter().find(|(c, r)| c.editable() && r.x_range().contains(p.x)).copied());
                            if let (true, false, false, Some((c, r))) = (only, m.command, m.shift, cell) {
                                pending.set(Some((id, c, now, r)));
                            }
                            actions.push(RowAction::Click { id, cmd: m.command, shift: m.shift });
                        } else if resp.secondary_clicked() && !this.selection.contains(&id) {
                            actions.push(RowAction::Click { id, cmd: false, shift: false });
                        }
                        resp.context_menu(|ui| this.row_menu(ui, id, playlist, &mut actions));
                    });
                });
        });

        // The cell being edited in place, and one waiting to open.
        let mut inline = inline.into_inner();
        if let Some(keep) = inline.as_ref().and_then(|e| e.done) {
            let ie = inline.take().unwrap();
            self.finish_inline_edit(ie, keep);
        }
        self.inline_edit = inline;
        self.inline_pending = pending.get();
        if let Some((id, col, at, _)) = self.inline_pending {
            // A press that began after the click (the second of a double-click) calls it off.
            let pressed = ui.ctx().input(|i| i.pointer.press_start_time()).is_some_and(|t| t > at);
            if pressed || !(self.selection.len() == 1 && self.selection.contains(&id)) {
                self.inline_pending = None;
            } else {
                // The cell opens at once, on the click.
                self.inline_pending = None;
                let text = self.lib.track(id).map(|t| match col {
                    Col::Key => t.key.clone(),
                    Col::Year => if t.year > 0 { t.year.to_string() } else { String::new() },
                    Col::Bpm => if t.bpm > 0.0 { format!("{:.2}", t.bpm) } else { String::new() },
                    c => c.text(t, self),
                });
                if let Some(text) = text {
                    self.inline_edit = Some(InlineEdit { id, col, text, focused: false, opened: at, done: None });
                }
            }
        }
        // A second press soon after the click that opened the cell: it was a double-click.
        if let Some(ie) = self.inline_edit.as_ref().filter(|e| now - e.opened < DOUBLE_CLICK_S) {
            let (id, opened) = (ie.id, ie.opened);
            if ui.ctx().input(|i| i.pointer.press_start_time()).is_some_and(|t| t > opened) {
                self.inline_edit = None;
                self.load_into_deck(id);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(DOUBLE_CLICK_S));
            }
        }

        // Artwork and preview thumbnails of rows that were drawn without them: a few
        // artworks per frame, thumbnails from the background loader.
        if let Some(at) = funnel_at {
            self.attr_edit = if self.attr_edit.is_some() { None } else { Some((at, self.prefs.hidden_attrs.clone())) };
        }
        self.attribute_filter(ui.ctx());
        // A preview started from an artwork stops when the pointer leaves that artwork.
        // (Each list — the main one, the sub browser — watches only its own artwork.)
        if let Some((id, _)) = self.art_preview.filter(|a| a.1 == self.in_sub) {
            if art_hover.get() != Some(id) {
                if self.preview.track_id == Some(id) {
                    self.preview_track(id, None);
                }
                self.art_preview = None;
            }
        }
        let art = missing_art.into_inner();
        for id in art.iter().take(16) {
            let _ = self.artwork_texture(ui.ctx(), *id);
        }
        if !art.is_empty() {
            ui.ctx().request_repaint();
        }
        self.thumbs.request(missing_thumb.into_inner());

        // Drop below the last row appends to the end of the playlist.
        if can_reorder {
            let rest = ui.available_rect_before_wrap();
            if rest.height() > 4.0 {
                let resp = ui.interact(rest, ui.scope_id().with("tail-drop"), Sense::hover());
                if let Some(p) = resp.dnd_release_payload::<DragTracks>() {
                    actions.push(RowAction::Reorder { before: None, ids: p.0.clone() });
                }
            }
        }

        if !tall
            && self.drag_columns(ui, &header_rects) {
                sort_by = None; // the release that ends a column drag is not a click on the header
            }
        if let Some(ColMenu::Fit(c)) = col_menu {
            self.col_fit = Some(c);
            ui.ctx().request_repaint();
        }
        if let Some(ColMenu::Toggle(c)) = col_menu {
            if let Some(pos) = self.prefs.columns.iter().position(|x| *x == c) {
                self.prefs.columns.remove(pos);
            } else {
                // A column switched on goes at the end; the user's order is kept.
                self.prefs.columns.push(c);
            }
            self.save_prefs();
        }
        if let Some(c) = sort_by {
            self.sort = if self.sort.0 == c { (c, !self.sort.1) } else { (c, true) };
        }
        for a in actions {
            self.apply_row_action(a, &rows, playlist);
        }
    }

    /// Drag a column header sideways to move the column: a ghost of the header follows the
    /// pointer and a blue line marks where it will go.
    fn drag_columns(&mut self, ui: &egui::Ui, cells: &[(Col, egui::Rect, egui::Id)]) -> bool {
        let rects: Vec<(Col, egui::Rect)> = cells.iter().map(|(c, r, _)| (*c, *r)).collect();
        let rects = &rects[..];
        let key = egui::Id::unique(("col-drag", self.in_sub));
        let mut dragging: Option<Col> = ui.ctx().data(|d| d.get_temp(key));
        let (pos, origin, decided, down, released) = ui.input(|i| {
            (i.pointer.interact_pos(), i.pointer.press_origin(), i.pointer.is_decidedly_dragging(), i.pointer.primary_down(), i.pointer.primary_released())
        });
        // A press on a column separator resizes the column. egui is then dragging the table's
        // resize handle: a strip a few points wide that runs the whole height of the table,
        // unlike a header cell, so a drag of such a widget is never a column move.
        let header_h = rects.first().map_or(0.0, |(_, r)| r.height());
        let resizing = ui.ctx().dragged_id().and_then(|id| ui.ctx().read_response(id)).is_some_and(|r| {
            r.rect.width() <= 2.0 * ui.style().interaction.resize_grab_radius_side + 2.0 && r.rect.height() > header_h * 1.5
        });
        if dragging.is_none() && decided && down && !resizing {
            if let Some((c, _)) = origin.and_then(|o| rects.iter().find(|(_, r)| r.contains(o))) {
                dragging = Some(*c);
                ui.ctx().data_mut(|d| d.insert_temp(key, *c));
            }
        }
        let dropped_key = egui::Id::unique(("col-dropped", self.in_sub));
        let now = ui.input(|i| i.time);
        let Some(col) = dragging else {
            // The release that ends a drag can come back as a click on a header a frame later.
            return ui.ctx().data(|d| d.get_temp::<f64>(dropped_key)).is_some_and(|t| now - t < 0.4);
        };
        let Some(pos) = pos else { return true };
        // Where it would land: before the header under the pointer, or after it past its middle.
        let target = rects.iter().enumerate().find(|(_, (_, r))| pos.x >= r.left() && pos.x < r.right()).map(|(k, (_, r))| if pos.x > r.center().x { k + 1 } else { k });
        let target = target.unwrap_or(if rects.first().is_some_and(|(_, r)| pos.x < r.left()) { 0 } else { rects.len() });
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("col-drag-ghost")));
        if let Some((_, r)) = rects.iter().find(|(c, _)| *c == col) {
            let ghost = egui::Rect::from_center_size(egui::pos2(pos.x, r.center().y), r.size());
            painter.rect_filled(ghost, 0.0, egui::Color32::from_rgba_unmultiplied(0x2c, 0x47, 0x66, 200));
            painter.text(ghost.left_center() + egui::vec2(6.0, 0.0), egui::Align2::LEFT_CENTER, col.name(), egui::FontId::proportional(14.0), egui::Color32::WHITE);
            let x = if target < rects.len() { rects[target].1.left() } else { rects.last().map_or(r.right(), |(_, r)| r.right()) };
            painter.line_segment([egui::pos2(x, r.top()), egui::pos2(x, r.bottom() + 6.0)], egui::Stroke::new(2.0, theme::ACCENT));
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if released || !down {
            ui.ctx().data_mut(|d| {
                d.remove::<Col>(key);
                d.insert_temp(dropped_key, now);
            });
            let cols = &mut self.prefs.columns;
            if let Some(from) = cols.iter().position(|c| *c == col) {
                let to = if target > from { target - 1 } else { target };
                if to != from && to < cols.len() {
                    let c = cols.remove(from);
                    cols.insert(to, c);
                    self.save_prefs();
                }
            }
        }
        true
    }

    pub(crate) fn controller_move(&mut self, rows: &[u32]) -> Option<RowAction> {
        // A controller's browse knob.
        if self.ctl.moves != 0 && self.has_keys() {
            let by = std::mem::take(&mut self.ctl.moves);
            if !rows.is_empty() {
                let cur = self.anchor.and_then(|a| rows.iter().position(|r| *r == a));
                let next = match cur {
                    None => 0,
                    Some(p) => (p as i64 + i64::from(by)).clamp(0, rows.len() as i64 - 1) as usize,
                };
                self.list_scroll = Some(next);
                return Some(RowAction::Click { id: rows[next], cmd: false, shift: false });
            }
        }
        None
    }

    fn keyboard(&mut self, ui: &egui::Ui, rows: &[u32], playlist: Option<u32>, actions: &mut Vec<RowAction>) {
        if let Some(action) = self.controller_move(rows) {
            actions.push(action);
        }
        if ui.ctx().text_edit_focused() || self.editing.is_some() || self.confirm.is_some() || !self.has_keys() {
            return;
        }
        let (all, del, up, down, enter, shift) = ui.input(|i| {
            (
                i.modifiers.command && i.key_pressed(egui::Key::A),
                i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::Enter),
                i.modifiers.shift,
            )
        });
        if all {
            self.selection = rows.iter().copied().collect();
        }
        if del && !self.selection.is_empty() && self.smart_view().is_none() {
            actions.push(if playlist.is_some() { RowAction::RemoveFromPlaylist } else { RowAction::RemoveFromCollection });
        }
        if (up || down) && !rows.is_empty() {
            let cur = self.anchor.and_then(|a| rows.iter().position(|r| *r == a));
            let next = match (cur, up) {
                (None, _) => 0,
                (Some(p), true) => p.saturating_sub(1),
                (Some(p), false) => (p + 1).min(rows.len() - 1),
            };
            actions.push(RowAction::Click { id: rows[next], cmd: false, shift });
            self.list_scroll = Some(next);
        }
        if enter {
            if let Some(a) = self.anchor {
                actions.push(RowAction::Load(a));
            }
        }
    }

    /// Alphabet Search (EXPORT mode, as rekordbox): letters typed while the list has the
    /// keyboard select the first track whose sorted column starts with them, scrolled to the
    /// top. A pause of a second starts a new search; with no match the selection stays.
    fn alphabet_search(&mut self, ui: &egui::Ui, rows: &[u32], actions: &mut Vec<RowAction>) {
        if self.performance() || !self.list_focus || ui.ctx().text_edit_focused() || self.editing.is_some() || self.confirm.is_some() || !self.has_keys() {
            return;
        }
        let (typed, now) = ui.input(|i| {
            let text: String = i
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Text(t) if !i.modifiers.command && !i.modifiers.ctrl => Some(t.as_str()),
                    _ => None,
                })
                .collect();
            (text, i.time)
        });
        if typed.trim().is_empty() {
            return;
        }
        if now - self.alpha.1 > ALPHA_PAUSE_S {
            self.alpha.0.clear();
        }
        self.alpha.0.push_str(&typed.to_lowercase());
        self.alpha.1 = now;
        let col = if self.sort.0 == Col::Index { Col::Title } else { self.sort.0 };
        let want = self.alpha.0.clone();
        let hit = rows.iter().position(|id| self.lib.track(*id).is_some_and(|t| col.text(t, self).to_lowercase().starts_with(&want)));
        if let Some(k) = hit {
            actions.push(RowAction::Click { id: rows[k], cmd: false, shift: false });
            self.list_scroll = Some(k);
            self.list_scroll_top = true;
        }
    }

    /// Whether a key goes to Alphabet Search rather than to the players: a letter or digit,
    /// with no ⌘ / Ctrl / Alt, while the track list has the keyboard in EXPORT mode.
    pub(crate) fn alpha_takes(&self, key: egui::Key, m: egui::Modifiers) -> bool {
        let name = key.name();
        self.list_focus && !self.performance() && !m.command && !m.ctrl && !m.alt && name.len() == 1 && name.chars().all(|c| c.is_ascii_alphanumeric())
    }

    fn row_menu(&self, ui: &mut egui::Ui, id: u32, playlist: Option<u32>, actions: &mut Vec<RowAction>) {
        let n = self.selection.len().max(1);
        theme::rb_menu_style(ui);
        // In rekordbox's groups: Load; analysis; playlists and tags; export; removal; the file.
        ui.menu_button("Load", |ui| {
            theme::rb_menu_style(ui);
            if self.performance() {
                for n in 1..=if self.perf_four() { 4u8 } else { 2 } {
                    if ui.button(format!("Deck {n}")).clicked() {
                        actions.push(RowAction::LoadTo(n, id));
                        ui.close();
                    }
                }
            } else if self.prefs.player_layout == crate::deck::PlayerLayout::Two {
                for n in [1u8, 2] {
                    if ui.button(format!("Player {}", crate::deck::deck_letter(n))).clicked() {
                        actions.push(RowAction::LoadTo(n, id));
                        ui.close();
                    }
                }
            } else if ui.button("Player A").clicked() {
                actions.push(RowAction::Load(id));
                ui.close();
            }
        });
        ui.separator();
        if ui.button(format!("Analyze Track{}", if n > 1 { "s" } else { "" })).clicked() {
            actions.push(RowAction::Analyze);
            ui.close();
        }
        ui.separator();
        ui.menu_button("Add To Playlist", |ui| {
            theme::rb_menu_style(ui);
            // Two columns, as rekordbox lays a long list of playlists out.
            let lists: Vec<_> = self.lib.playlists.iter().filter(|p| p.editable()).collect();
            let half = lists.len().div_ceil(2);
            ui.horizontal_top(|ui| {
                for part in lists.chunks(half.max(1)) {
                    ui.vertical(|ui| {
                        for p in part {
                            let mut path = self.lib.folder_path(p.id);
                            path.push(p.name.clone());
                            if ui.button(format!("☰ {}", path.join(" / "))).clicked() {
                                actions.push(RowAction::AddTo(p.id));
                                ui.close();
                            }
                        }
                    });
                }
            });
            ui.separator();
            if ui.button("New Playlist from Selection").clicked() {
                actions.push(RowAction::NewPlaylistWithSelection);
                ui.close();
            }
        });
        {
            let sel: Vec<u32> = if self.selection.is_empty() { vec![id] } else { self.selection.iter().copied().collect() };
            let all_in = sel.iter().all(|i| self.prefs.tag_list.contains(i));
            let (label, add) = if all_in { ("Remove From Tag List", false) } else { ("Add To Tag List", true) };
            if ui.button(label).clicked() {
                actions.push(RowAction::TagList(add));
                ui.close();
            }
        }
        if self.prefs.settings.hot_cue_bank_lists {
            ui.menu_button("Add Hot Cues to Bank List", |ui| {
                for b in &self.lib.hot_cue_banks {
                    let label = format!("{} ({}/{})", b.name, b.entries.len(), rekordcraft_core::library::BANK_SLOTS);
                    if ui.button(label).clicked() {
                        actions.push(RowAction::AddToBank(Some(b.id)));
                        ui.close();
                    }
                }
                if !self.lib.hot_cue_banks.is_empty() {
                    ui.separator();
                }
                if ui.button("New Bank List").clicked() {
                    actions.push(RowAction::AddToBank(None));
                    ui.close();
                }
            });
        }
        ui.menu_button("Color", |ui| {
            for i in 0..COLOR_NAMES.len() {
                let name = self.prefs.settings.color_name(i);
                let c = theme::track_color(i as u8 + 1);
                if ui.button(RichText::new(format!("■ {name}")).color(c)).clicked() {
                    actions.push(RowAction::SetColor(i as u8 + 1));
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("No Color").clicked() {
                actions.push(RowAction::SetColor(0));
                ui.close();
            }
        });
        ui.menu_button("Rating", |ui| {
            for r in (0..=5u8).rev() {
                let label = if r == 0 { "No rating".to_string() } else { "★".repeat(r as usize) };
                if ui.button(label).clicked() {
                    actions.push(RowAction::SetRatingSelected(r));
                    ui.close();
                }
            }
        });
        ui.menu_button("Track Type", |ui| {
            theme::rb_menu_style(ui);
            use rekordcraft_core::library::TrackType;
            let now = self.lib.track(id).map(|t| t.track_type).unwrap_or_default();
            for (t, label) in [(TrackType::OneShot, "Oneshot Sample"), (TrackType::Loop, "Loop Sample"), (TrackType::Normal, "Normal Track")] {
                // As rekordbox's: the track's current type is the greyed-out item.
                if ui.add_enabled(t != now, egui::Button::new(label)).clicked() {
                    actions.push(RowAction::SetTrackType(t));
                    ui.close();
                }
            }
        });
        ui.menu_button("My Tag", |ui| {
            let sel: Vec<u32> = if self.selection.is_empty() { vec![id] } else { self.selection.iter().copied().collect() };
            for c in &self.lib.my_tags {
                ui.label(RichText::new(&c.name).color(theme::DIM).size(11.0));
                for t in &c.tags {
                    let have = sel.iter().filter(|i| self.lib.track(**i).is_some_and(|x| x.tags.contains(&t.id))).count();
                    let mut on = have == sel.len();
                    if ui.checkbox(&mut on, &t.name).clicked() {
                        actions.push(RowAction::Tag(t.id, on));
                    }
                }
            }
        });
        ui.separator();
        ui.add_enabled_ui(!self.jobs.busy() && !self.devices.is_empty(), |ui| {
            ui.menu_button("Export Track", |ui| {
                theme::rb_menu_style(ui);
                for d in &self.devices {
                    let name = d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| d.display().to_string());
                    if ui.button(name).clicked() {
                        actions.push(RowAction::Export(d.clone()));
                        ui.close();
                    }
                }
            });
        });
        ui.separator();
        if ui.add_enabled(playlist.is_some(), egui::Button::new("Remove From Playlist")).clicked() {
            actions.push(RowAction::RemoveFromPlaylist);
            ui.close();
        }
        if ui.button("Remove From Collection").clicked() {
            actions.push(RowAction::RemoveFromCollection);
            ui.close();
        }
        ui.separator();
        if ui.button("Show Information").clicked() {
            actions.push(RowAction::Info);
            ui.close();
        }
        if ui.button("Show in Finder").clicked() {
            actions.push(RowAction::Reveal);
            ui.close();
        }
        if ui.button(if self.missing.contains(&id) { "Relocate…" } else { "Relocate to another file…" }).clicked() {
            actions.push(RowAction::Relocate(id));
            ui.close();
        }
    }

    fn selected_ids(&self, rows: &[u32]) -> Vec<u32> {
        rows.iter().filter(|r| self.selection.contains(r)).copied().collect()
    }

    pub(crate) fn apply_row_action(&mut self, a: RowAction, rows: &[u32], playlist: Option<u32>) {
        let sel = self.selected_ids(rows);
        match a {
            RowAction::Click { id, cmd, shift } => {
                // A click on a track is the knob's press into the list: the knob browses the tracks.
                self.ctl.tree_focus = false;
                if shift {
                    if let (Some(a), Some(b)) = (
                        self.anchor.and_then(|a| rows.iter().position(|r| *r == a)),
                        rows.iter().position(|r| *r == id),
                    ) {
                        if !cmd {
                            self.selection.clear();
                        }
                        self.selection.extend(&rows[a.min(b)..=a.max(b)]);
                        return;
                    }
                }
                if cmd {
                    if !self.selection.remove(&id) {
                        self.selection.insert(id);
                    }
                } else {
                    self.selection.clear();
                    self.selection.insert(id);
                }
                self.anchor = Some(id);
            }
            RowAction::Load(id) => self.load_into_deck(id),
            RowAction::LoadTo(n, id) if self.performance() => self.perf_load(n, id),
            RowAction::LoadTo(n, id) => self.with_deck(n, |s| s.load_into_deck(id)),
            RowAction::Analyze => self.analyze(sel),
            RowAction::AddTo(pid) => {
                if let Some(p) = self.lib.playlist_mut(pid) {
                    p.track_ids.extend(sel.iter().copied());
                    self.status = format!("Added {} track(s) to {}", sel.len(), p.name);
                }
                self.save();
            }
            RowAction::AddToBank(Some(b)) => self.add_hot_cues_to_bank(b, &sel),
            RowAction::AddToBank(None) => {
                self.new_bank(&sel);
            }
            RowAction::NewPlaylistWithSelection => {
                let parent = match self.view {
                    View::Playlist(p) => self.lib.playlists.iter().find(|x| x.id == p).map(|x| x.parent).unwrap_or(0),
                    _ => 0,
                };
                let id = self.lib.create_node("New Playlist", parent, false);
                if let Some(p) = self.lib.playlist_mut(id) {
                    p.track_ids = sel;
                }
                self.renaming = Some((id, "New Playlist".into()));
                self.rename_needs_focus = true;
                self.save();
            }
            RowAction::SetColor(c) => {
                for id in sel {
                    if let Some(t) = self.lib.track_mut(id) {
                        t.color = c;
                    }
                }
                self.save();
            }
            RowAction::Preview(id, at) => {
                self.art_preview = None;
                self.preview_track(id, at);
            }
            RowAction::ArtPreview(id, at) => {
                self.preview_track(id, Some(at));
                self.art_preview = Some((id, self.in_sub));
            }
            RowAction::TagList(add) => {
                let list = &mut self.prefs.tag_list;
                if add {
                    for id in sel {
                        if !list.contains(&id) && list.len() < 100 {
                            list.push(id);
                        }
                    }
                } else {
                    list.retain(|i| !sel.contains(i));
                }
                self.save_prefs();
            }
            RowAction::SetRating(id, r) => {
                if let Some(t) = self.lib.track_mut(id) {
                    t.rating = r;
                }
                self.save();
            }
            RowAction::SetRatingSelected(r) => {
                for id in sel {
                    if let Some(t) = self.lib.track_mut(id) {
                        t.rating = r;
                    }
                }
                self.save();
            }
            RowAction::SetTrackType(ty) => {
                for id in sel {
                    if let Some(t) = self.lib.track_mut(id) {
                        t.track_type = ty;
                    }
                }
                self.save();
            }
            RowAction::Tag(tag, on) => {
                self.lib.set_tag(&sel, tag, on);
                self.save();
            }
            RowAction::Info => self.open_editor(sel),
            RowAction::Export(d) => self.export_to(d, ExportRequest { track_ids: sel, playlist_ids: vec![], ..Default::default() }),
            RowAction::Reveal => {
                if let Some(t) = sel.first().and_then(|id| self.lib.track(*id)) {
                    crate::platform::reveal(&t.path);
                }
            }
            RowAction::Relocate(id) => {
                let start = self.lib.track(id).and_then(|t| t.path.parent().filter(|d| d.is_dir()).map(|d| d.to_path_buf()));
                let mut dialog = rfd::FileDialog::new().add_filter("Audio", &rekordcraft_core::library::AUDIO_EXTENSIONS);
                if let Some(d) = start {
                    dialog = dialog.set_directory(d);
                }
                if let Some(f) = dialog.pick_file() {
                    match self.lib.set_track_file(id, &f) {
                        Ok(()) => {
                            self.waveform_cache.remove(&id);
                            self.refresh_missing();
                            self.status = format!("Relocated to {}", f.display());
                            self.save();
                        }
                        Err(e) => self.status = format!("Could not relocate: {e:#}"),
                    }
                }
            }
            RowAction::RemoveFromPlaylist => {
                if let Some(p) = playlist.and_then(|pid| self.lib.playlist_mut(pid)) {
                    p.track_ids.retain(|id| !sel.contains(id));
                }
                self.selection.clear();
                self.save();
            }
            RowAction::RemoveFromCollection => {
                if !sel.is_empty() {
                    self.confirm = Some(Confirm::RemoveFromCollection(sel));
                }
            }
            RowAction::Reorder { before, ids } => {
                let Some(p) = playlist.and_then(|pid| self.lib.playlist_mut(pid)) else { return };
                if before.is_some_and(|b| ids.contains(&b)) {
                    return;
                }
                // Tracks already in the playlist move; tracks from elsewhere are inserted.
                p.track_ids.retain(|id| !ids.contains(id));
                let at = before.and_then(|b| p.track_ids.iter().position(|x| *x == b)).unwrap_or(p.track_ids.len());
                for (k, id) in ids.iter().enumerate() {
                    p.track_ids.insert(at + k, *id);
                }
                self.save();
            }
        }
    }

    pub(crate) fn open_editor(&mut self, ids: Vec<u32>) {
        self.editing = self.editor_for(ids);
    }

    /// Track Information's fields for `ids` as they are now.
    fn editor_for(&self, ids: Vec<u32>) -> Option<TrackEdit> {
        let first = ids.first().and_then(|id| self.lib.track(*id))?;
        let multi = ids.len() > 1;
        let pick = |f: fn(&Track) -> String| if multi { String::new() } else { f(first) };
        Some(TrackEdit {
            title: pick(|t| t.title.clone()),
            artist: pick(|t| t.artist.clone()),
            album: pick(|t| t.album.clone()),
            genre: pick(|t| t.genre.clone()),
            label: pick(|t| t.label.clone()),
            remixer: pick(|t| t.remixer.clone()),
            composer: pick(|t| t.composer.clone()),
            key: pick(|t| t.key.clone()),
            comment: pick(|t| t.comment.clone()),
            year: pick(|t| if t.year > 0 { t.year.to_string() } else { String::new() }),
            rating: if multi { 0 } else { first.rating },
            color: if multi { 0 } else { first.color },
            touched: Vec::new(),
            ids,
        })
    }

    /// A BPM typed for a track, as rekordbox (and rbxport) take one: the whole beat grid at the
    /// new tempo from its first beat, the bars numbered as they were. Refused for a locked grid
    /// or a tempo outside 40–300 BPM (what grids hold).
    pub(crate) fn set_track_bpm(&mut self, id: u32, text: &str) {
        let Ok(bpm) = text.trim().replace(',', ".").parse::<f32>() else {
            self.status = format!("{text:?} is not a BPM");
            return;
        };
        if !(40.0..=300.0).contains(&bpm) {
            self.status = format!("{bpm} is outside 40 to 300 BPM");
            return;
        }
        if self.lib.track(id).is_some_and(|t| t.grid_locked) {
            self.status = "The beat grid is locked. Unlock it to change the BPM.".into();
            return;
        }
        if let Some(mut a) = self.lib.load_analysis(id) {
            if let Some(first) = a.beats.first().copied() {
                a.set_sections(&[rekordcraft_core::analysis::GridSection { start_ms: f64::from(first.time_ms), bpm, number: first.number }]);
                a.bpm = rekordcraft_core::analysis::round_bpm(bpm);
                let _ = self.lib.store_analysis(id, &a);
                self.lib.apply_analysis(id, &a);
                self.waveform_cache.remove(&id);
            }
        }
        if let Some(t) = self.lib.track_mut(id) {
            t.bpm = rekordcraft_core::analysis::round_bpm(bpm);
        }
        self.status = format!("BPM set to {:.2}", rekordcraft_core::analysis::round_bpm(bpm));
        self.save();
    }

    /// A cell edited in the list (Enter, or a click elsewhere) goes in as a Track Information
    /// edit of that field; Escape drops it.
    fn finish_inline_edit(&mut self, ie: InlineEdit, keep: bool) {
        if !keep {
            return;
        }
        if ie.col == Col::Bpm {
            self.set_track_bpm(ie.id, &ie.text);
            return;
        }
        let Some(mut ed) = self.editor_for(vec![ie.id]) else { return };
        let v = ie.text;
        let field = match ie.col {
            Col::Title => &mut ed.title,
            Col::Artist => &mut ed.artist,
            Col::Album => &mut ed.album,
            Col::Genre => &mut ed.genre,
            Col::Label => &mut ed.label,
            Col::Remixer => &mut ed.remixer,
            Col::Comment => &mut ed.comment,
            Col::Year => &mut ed.year,
            Col::Key => &mut ed.key,
            _ => return,
        };
        if field.trim() == v.trim() {
            return;
        }
        *field = v;
        self.apply_track_edit(ed);
    }

    pub fn track_editor(&mut self, ctx: &egui::Context) {
        let Some(ed) = self.editing.as_mut() else { return };
        let multi = ed.ids.len() > 1;
        let first = ed.ids[0];
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        let info = self.lib.track(first).map(|t| {
            (
                t.path.display().to_string(),
                format!(
                    "{} · {} Hz · {} bit · {} kbps · {:.1} MB",
                    rekordcraft_core::library::extension(&t.path).to_uppercase(),
                    t.sample_rate,
                    t.bit_depth,
                    t.bitrate,
                    t.file_size as f64 / 1_048_576.0
                ),
            )
        });
        // My Tags, as rekordbox shows them with a track's information: each category's tags,
        // lit when the track (every selected track) has it; a click puts it on or takes it off.
        type Chips = Vec<(u32, String, bool)>;
        let my_tags: Vec<(String, Chips)> = self
            .lib
            .my_tags
            .iter()
            .map(|c| {
                let tags = c
                    .tags
                    .iter()
                    .map(|t| (t.id, t.name.clone(), ed.ids.iter().all(|id| self.lib.track(*id).is_some_and(|x| x.tags.contains(&t.id)))))
                    .collect();
                (c.name.clone(), tags)
            })
            .collect();
        let mut toggles: Vec<(u32, bool)> = Vec::new();
        let title = if multi { format!("Track Information — {} tracks", ed.ids.len()) } else { "Track Information".to_string() };
        egui::Window::new(title)
            .id(egui::Id::unique("track-editor"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .show(ctx, |ui| {
                egui::Grid::new("edit-grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    let field = |ui: &mut egui::Ui, name: &'static str, v: &mut String, touched: &mut Vec<&'static str>| {
                        ui.label(RichText::new(name).color(theme::DIM));
                        let hint = if multi { "(keep)" } else { "" };
                        if ui.add(egui::TextEdit::singleline(v).desired_width(320.0).hint_text(hint)).changed() && !touched.contains(&name) {
                            touched.push(name);
                        }
                        ui.end_row();
                    };
                    let t = &mut ed.touched;
                    field(ui, "Title", &mut ed.title, t);
                    field(ui, "Artist", &mut ed.artist, t);
                    field(ui, "Album", &mut ed.album, t);
                    field(ui, "Genre", &mut ed.genre, t);
                    field(ui, "Label", &mut ed.label, t);
                    field(ui, "Remixer", &mut ed.remixer, t);
                    field(ui, "Composer", &mut ed.composer, t);
                    field(ui, "Key", &mut ed.key, t);
                    field(ui, "Year", &mut ed.year, t);
                    field(ui, "Comments", &mut ed.comment, t);
                    ui.label(RichText::new("Rating").color(theme::DIM));
                    if let Some(n) = stars(ui, ed.rating, None) {
                        ed.rating = if n == ed.rating { 0 } else { n };
                        if !ed.touched.contains(&"Rating") {
                            ed.touched.push("Rating");
                        }
                    }
                    ui.end_row();
                    ui.label(RichText::new("Color").color(theme::DIM));
                    ui.horizontal(|ui| {
                        for c in 0..=8u8 {
                            let (r, resp) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::click());
                            let fill = if c == 0 { egui::Color32::from_gray(60) } else { theme::track_color(c) };
                            ui.painter().rect_filled(r.shrink(2.0), 2.0, fill);
                            if ed.color == c {
                                ui.painter().rect_stroke(r, 2.0, egui::Stroke::new(1.5, egui::Color32::WHITE), egui::StrokeKind::Inside);
                            }
                            if resp.clicked() {
                                ed.color = c;
                                if !ed.touched.contains(&"Color") {
                                    ed.touched.push("Color");
                                }
                            }
                        }
                    });
                    ui.end_row();
                    for (cat, tags) in &my_tags {
                        ui.label(RichText::new(cat).color(theme::DIM));
                        ui.horizontal_wrapped(|ui| {
                            ui.set_max_width(320.0);
                            for (id, name, on) in tags {
                                if ui.add(egui::Button::selectable(*on, RichText::new(name).size(11.5))).clicked() {
                                    toggles.push((*id, !on));
                                }
                            }
                        });
                        ui.end_row();
                    }
                });
                if let (Some((path, fmt)), false) = (&info, multi) {
                    ui.add_space(6.0);
                    ui.label(RichText::new(fmt).color(theme::DIM).size(11.0));
                    ui.label(RichText::new(path).color(theme::DIM).size(11.0));
                }
                ui.add_space(8.0);
                ui.checkbox(&mut self.prefs.settings.write_tags, RichText::new("Also write to the audio files' tags").size(11.5));
                ui.label(
                    RichText::new(if self.prefs.settings.write_tags {
                        "Title, artist, album, genre, label, remixer, composer, key, year and comments go into the files; rating and colour stay in the collection."
                    } else {
                        "Changes apply to the rekordcraft collection and the next export; the files are not changed."
                    })
                    .color(theme::DIM)
                    .size(11.0),
                );
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                    if ui.add(egui::Button::new("OK").fill(theme::ACCENT_DARK)).clicked() {
                        apply = true;
                    }
                });
            });
        if !toggles.is_empty() {
            let ids = self.editing.as_ref().map(|e| e.ids.clone()).unwrap_or_default();
            for (tag, on) in toggles {
                self.lib.set_tag(&ids, tag, on);
            }
            self.save();
        }
        if apply {
            self.save_prefs();
            let ed = self.editing.take().unwrap();
            self.apply_track_edit(ed);
        } else if cancel || !open {
            self.editing = None;
        }
    }

    /// Apply a Track Information edit (from the window, or a cell edited in the list): the
    /// fields it changed, on its tracks, written to the files' tags when that is on.
    pub(crate) fn apply_track_edit(&mut self, ed: TrackEdit) {
        let multi = ed.ids.len() > 1;
        let set = |name: &str| !multi || ed.touched.contains(&name);
            let mut failed = Vec::new();
            let mut written = 0;
            for id in &ed.ids {
                let Some(t) = self.lib.track_mut(*id) else { continue };
                let before = t.clone();
                if set("Title") {
                    t.title = ed.title.trim().to_string();
                }
                if set("Artist") {
                    t.artist = ed.artist.trim().to_string();
                }
                if set("Album") {
                    t.album = ed.album.trim().to_string();
                }
                if set("Genre") {
                    t.genre = ed.genre.trim().to_string();
                }
                if set("Label") {
                    t.label = ed.label.trim().to_string();
                }
                if set("Remixer") {
                    t.remixer = ed.remixer.trim().to_string();
                }
                if set("Composer") {
                    t.composer = ed.composer.trim().to_string();
                }
                if set("Key") {
                    t.key = if ed.key.trim().is_empty() { String::new() } else { rekordcraft_core::key::classic(ed.key.trim()) };
                }
                if set("Year") {
                    t.year = ed.year.trim().parse().unwrap_or(0);
                }
                if set("Comments") {
                    t.comment = ed.comment.trim().to_string();
                }
                if set("Rating") {
                    t.rating = ed.rating;
                }
                if set("Color") {
                    t.color = ed.color;
                }
                if self.prefs.settings.write_tags {
                    use rekordcraft_core::tags::Field;
                    let changed: Vec<Field> = Field::ALL
                        .into_iter()
                        .filter(|f| match f {
                            Field::Title => t.title != before.title,
                            Field::Artist => t.artist != before.artist,
                            Field::Album => t.album != before.album,
                            Field::Genre => t.genre != before.genre,
                            Field::Label => t.label != before.label,
                            Field::Remixer => t.remixer != before.remixer,
                            Field::Composer => t.composer != before.composer,
                            Field::Key => t.key != before.key,
                            Field::Year => t.year != before.year,
                            Field::Comment => t.comment != before.comment,
                        })
                        .collect();
                    if !changed.is_empty() {
                        match rekordcraft_core::tags::write(t, &changed) {
                            Ok(()) => {
                                written += 1;
                                t.file_size = std::fs::metadata(&t.path).map_or(t.file_size, |m| m.len());
                            }
                            Err(e) => failed.push(format!("{}: {e:#}", t.path.display())),
                        }
                    }
                }
            }
            self.status = match (written, failed.first()) {
                (_, Some(e)) => format!("Updated {} track(s); could not write tags to {} file(s), e.g. {e}", ed.ids.len(), failed.len()),
                (0, None) => format!("Updated {} track(s)", ed.ids.len()),
                (n, None) => format!("Updated {} track(s), tags written to {n} file(s)", ed.ids.len()),
            };
            self.save();
    }
}

impl App {
    /// The My Tag panel: one row per category. In tag mode a click puts the tag on the selected
    /// tracks (or takes it off when they all have it); in filter mode it narrows the list.
    fn my_tag_panel(&mut self, ui: &mut egui::Ui, rows: &[u32]) {
        let sel: Vec<u32> = rows.iter().filter(|r| self.selection.contains(r)).copied().collect();
        let mut toggle: Option<(u32, bool)> = None;
        let mut filter_toggle: Option<u32> = None;
        let mut add_in: Option<u32> = None;
        let mut delete: Option<u32> = None;
        let mut start_rename: Option<(bool, u32, String)> = None;
        let mut commit_rename = false;
        let mut cancel_rename = false;

        egui::Frame::new().fill(egui::Color32::from_rgb(0x1a, 0x1c, 0x1f)).corner_radius(4).inner_margin(6).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tag_filter_mode, false, "Tag tracks");
                ui.selectable_value(&mut self.tag_filter_mode, true, "Filter");
                if self.tag_filter_mode {
                    ui.label(RichText::new("Click tags to show only tracks that have all of them").color(theme::DIM).size(11.0));
                    if !self.tag_filter.is_empty() && ui.small_button("✕ Clear filter").clicked() {
                        self.tag_filter.clear();
                    }
                } else if sel.is_empty() {
                    ui.label(RichText::new("Select tracks, then click a tag to add or remove it").color(theme::DIM).size(11.0));
                } else {
                    ui.label(RichText::new(format!("{} selected", sel.len())).color(theme::DIM).size(11.0));
                }
            });
            ui.add_space(2.0);
            let cats = self.lib.my_tags.clone();
            egui::Grid::new("my-tag-grid").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                for c in &cats {
                    // Category name (double-click to rename).
                    match &mut self.tag_renaming {
                        Some((true, id, text)) if *id == c.id => {
                            let r = ui.add(egui::TextEdit::singleline(text).desired_width(110.0));
                            r.request_focus();
                            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                cancel_rename = true;
                            } else if r.lost_focus() {
                                commit_rename = true;
                            }
                        }
                        _ => {
                            let r = ui.add(egui::Label::new(RichText::new(&c.name).color(theme::DIM).strong()).sense(Sense::click()));
                            if r.double_clicked() {
                                start_rename = Some((true, c.id, c.name.clone()));
                            }
                            r.on_hover_text("Double-click to rename");
                        }
                    }
                    ui.horizontal_wrapped(|ui| {
                        for t in &c.tags {
                            if let Some((false, id, text)) = &mut self.tag_renaming {
                                if *id == t.id {
                                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(100.0));
                                    r.request_focus();
                                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                        cancel_rename = true;
                                    } else if r.lost_focus() {
                                        commit_rename = true;
                                    }
                                    continue;
                                }
                            }
                            let have = sel.iter().filter(|id| self.lib.track(**id).is_some_and(|x| x.tags.contains(&t.id))).count();
                            let filtered = self.tag_filter.contains(&t.id);
                            let (fill, stroke, text) = if self.tag_filter_mode {
                                if filtered {
                                    (theme::ACCENT_DARK, theme::ACCENT, egui::Color32::WHITE)
                                } else {
                                    (egui::Color32::TRANSPARENT, egui::Color32::from_gray(70), egui::Color32::from_gray(200))
                                }
                            } else if !sel.is_empty() && have == sel.len() {
                                (egui::Color32::from_rgb(0x2c, 0x6e, 0x3a), egui::Color32::from_rgb(0x50, 0xd0, 0x70), egui::Color32::WHITE)
                            } else if have > 0 {
                                (egui::Color32::TRANSPARENT, egui::Color32::from_rgb(0x50, 0xd0, 0x70), egui::Color32::from_gray(220))
                            } else {
                                (egui::Color32::TRANSPARENT, egui::Color32::from_gray(70), egui::Color32::from_gray(200))
                            };
                            let r = ui.add(
                                egui::Button::new(RichText::new(&t.name).size(12.0).color(text))
                                    .fill(fill)
                                    .stroke(egui::Stroke::new(1.0, stroke))
                                    .corner_radius(9),
                            );
                            if r.clicked() {
                                if self.tag_filter_mode {
                                    filter_toggle = Some(t.id);
                                } else if !sel.is_empty() {
                                    toggle = Some((t.id, have < sel.len()));
                                }
                            }
                            if r.double_clicked() {
                                start_rename = Some((false, t.id, t.name.clone()));
                            }
                            r.context_menu(|ui| {
                                if ui.button("Rename").clicked() {
                                    start_rename = Some((false, t.id, t.name.clone()));
                                    ui.close();
                                }
                                if ui.button("Delete Tag").clicked() {
                                    delete = Some(t.id);
                                    ui.close();
                                }
                            });
                        }
                        if ui.small_button("＋").on_hover_text("New tag in this category").clicked() {
                            add_in = Some(c.id);
                        }
                    });
                    ui.end_row();
                }
            });
        });

        if let Some((tag, on)) = toggle {
            self.lib.set_tag(&sel, tag, on);
            self.save();
        }
        if let Some(t) = filter_toggle {
            if !self.tag_filter.remove(&t) {
                self.tag_filter.insert(t);
            }
        }
        if let Some(c) = add_in {
            let id = self.lib.add_tag(c, "New Tag");
            self.tag_renaming = Some((false, id, "New Tag".into()));
            self.save();
        }
        if let Some(id) = delete {
            self.lib.delete_tag(id);
            self.tag_filter.remove(&id);
            self.save();
        }
        if let Some(r) = start_rename {
            self.tag_renaming = Some(r);
        }
        if cancel_rename {
            self.tag_renaming = None;
        } else if commit_rename {
            if let Some((is_cat, id, text)) = self.tag_renaming.take() {
                let text = text.trim().to_string();
                if !text.is_empty() {
                    if is_cat {
                        if let Some(c) = self.lib.my_tags.iter_mut().find(|c| c.id == id) {
                            c.name = text;
                        }
                    } else {
                        self.lib.rename_tag(id, &text);
                    }
                    self.save();
                }
            }
        }
    }
}

/// What the header's context menu asked for.
#[derive(Clone, Copy)]
enum ColMenu {
    Toggle(Col),
    /// Auto-fit one column, or all (None).
    Fit(Option<Col>),
}

/// The columns in the order of rekordbox's header menu.
const MENU_ORDER: [Col; 20] = [
    Col::Index,
    Col::Preview,
    Col::Artwork,
    Col::Title,
    Col::Artist,
    Col::Bpm,
    Col::Comment,
    Col::Rating,
    Col::Time,
    Col::FileType,
    Col::Year,
    Col::Remixer,
    Col::Label,
    Col::Key,
    Col::Bitrate,
    Col::DateAdded,
    Col::Color,
    Col::MyTag,
    Col::Genre,
    Col::Album,
];

/// rekordbox's header menu: Auto-fit this column / all columns, then every column with a tick
/// on those shown. The title and the column the list is sorted by can't be hidden.
fn column_menu(ui: &mut egui::Ui, cols: &[Col], here: Option<Col>, sorted: Col, out: &mut Option<ColMenu>) {
    ui.set_min_width(190.0);
    if theme::menu_tick(ui, false, here.is_some_and(Col::fits), "Auto-fit this column") {
        *out = Some(ColMenu::Fit(here));
        ui.close();
    }
    if theme::menu_tick(ui, false, true, "Auto-fit all columns") {
        *out = Some(ColMenu::Fit(None));
        ui.close();
    }
    ui.separator();
    for c in MENU_ORDER {
        if theme::menu_tick(ui, cols.contains(&c), c != Col::Title && c != sorted, c.menu_name()) {
            *out = Some(ColMenu::Toggle(c));
            ui.close();
        }
    }
}

/// Five clickable stars; returns the clicked star count.
pub(crate) fn stars(ui: &mut egui::Ui, rating: u8, outline: Option<egui::Color32>) -> Option<u8> {
    // Drawn as shapes sized to the cell, so all five always fit whatever the list font is.
    let avail = ui.available_rect_before_wrap();
    let gap = 2.0;
    let size = ((avail.width() - 4.0 * gap) / 5.0).min(avail.height() - 4.0).clamp(6.0, 15.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(5.0 * size + 4.0 * gap, avail.height()), Sense::click());
    let hover = resp.hover_pos().map(|p| (((p.x - rect.left()) / (size + gap)).floor() as i32 + 1).clamp(1, 5) as u8);
    let p = ui.painter();
    for n in 1..=5u8 {
        let c = egui::pos2(rect.left() + (n - 1) as f32 * (size + gap) + size / 2.0, rect.center().y);
        let pts = star_points(c, size / 2.0);
        if n <= rating {
            // A star is not convex: fill it as five triangles around the middle.
            let gold = egui::Color32::from_rgb(0xf2, 0xc9, 0x4c);
            for k in 0..10 {
                p.add(egui::Shape::convex_polygon(vec![c, pts[k], pts[(k + 1) % 10]], gold, egui::Stroke::NONE));
            }
        } else {
            // Light outlines, as rekordbox's; green on a track loaded on a deck.
            let grey = if hover.is_some_and(|h| n <= h) { egui::Color32::WHITE } else { outline.unwrap_or(egui::Color32::from_gray(0xb4)) };
            p.add(egui::Shape::closed_line(pts, egui::Stroke::new(1.0, grey)));
        }
    }
    if resp.clicked() { hover } else { None }
}

/// The ten corners of a five-pointed star around `c`, the first pointing up.
fn star_points(c: egui::Pos2, r: f32) -> Vec<egui::Pos2> {
    (0..10)
        .map(|k| {
            let a = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
            let rad = if k % 2 == 0 { r } else { r * 0.42 };
            c + egui::vec2(a.cos(), a.sin()) * rad
        })
        .collect()
}

/// The funnel in the first column header: shows or hides the Track Filter (blue while a
/// filter is on).
/// A tick box as rekordbox draws them: a light square outline with a tick when on. Returns
/// true when clicked.
fn tick_box(ui: &mut egui::Ui, on: &mut bool, label: &str) -> bool {
    let galley = ui.painter().layout_no_wrap(label.to_string(), egui::FontId::proportional(14.0), theme::TEXT);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0 + galley.size().x, 18.0), Sense::click());
    let b = egui::Rect::from_min_size(egui::pos2(rect.left(), rect.center().y - 6.5), egui::vec2(13.0, 13.0));
    let p = ui.painter();
    let c = if resp.hovered() { egui::Color32::WHITE } else { egui::Color32::from_gray(0xd8) };
    p.rect_stroke(b, 1.0, egui::Stroke::new(1.2, c), egui::StrokeKind::Inside);
    if *on {
        p.add(egui::Shape::line(vec![b.left_center() + egui::vec2(2.5, 0.5), b.center_bottom() + egui::vec2(-1.0, -3.0), b.right_top() + egui::vec2(-2.5, 3.0)], egui::Stroke::new(1.4, c)));
    }
    p.galley(egui::pos2(rect.left() + 22.0, rect.center().y - galley.size().y / 2.0), galley, theme::TEXT);
    if resp.clicked() {
        *on = !*on;
        return true;
    }
    false
}

/// The play / skip button over a hovered artwork cell. `playing_at` is the preview position
/// (0–1) when this row's track is previewing. Returns where to play from when clicked.
fn artwork_button(ui: &mut egui::Ui, id: u32, playing_at: Option<f32>) -> Option<PreviewAt> {
    let cell = ui.max_rect();
    let hover = ui.rect_contains_pointer(cell);
    if !hover {
        return None;
    }
    let rad = (cell.height() * 0.5 - 1.0).clamp(6.0, 14.0);
    let c = cell.center();
    let btn = egui::Rect::from_center_size(c, egui::vec2(rad * 2.0, rad * 2.0));
    let resp = ui.interact(btn, ui.scope_id().with(("art-play", id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let icon = if playing_at.is_some() { theme::ArtIcon::Skip } else { theme::ArtIcon::Play };
    theme::art_icon(ui.painter(), c, rad, icon, resp.hovered());
    if !resp.clicked() {
        return None;
    }
    // Play from the start, or skip an eighth of the track ahead.
    Some(PreviewAt::Fraction(playing_at.map_or(0.0, |f| (f + 0.125).min(0.99))))
}

/// The header funnel: lit while the attribute filter hides something; returns its rect when
/// clicked.
fn filter_button(ui: &mut egui::Ui, active: bool) -> Option<egui::Rect> {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::click());
    let c = rect.center();
    let color = if active { theme::ACCENT } else if resp.hovered() { theme::TEXT } else { theme::DIM };
    let top = vec![egui::pos2(c.x - 5.0, c.y - 4.0), egui::pos2(c.x + 5.0, c.y - 4.0), egui::pos2(c.x, c.y + 1.0)];
    ui.painter().add(egui::Shape::convex_polygon(top, color, egui::Stroke::NONE));
    ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(c.x - 1.0, c.y), egui::pos2(c.x + 1.0, c.y + 5.0)), 0.0, color);
    resp.on_hover_text("Filter tracks by attribute").clicked().then_some(rect)
}

impl App {
    /// The funnel's window: a tick per track attribute (and Select All); OK applies, Cancel
    /// or a click elsewhere drops the changes.
    fn attribute_filter(&mut self, ctx: &egui::Context) {
        let Some((at, mut hidden)) = self.attr_edit.take() else { return };
        let mut done: Option<bool> = None;
        let area = egui::Area::new(egui::Id::unique("attr_filter")).order(egui::Order::Foreground).fixed_pos(at + egui::vec2(-4.0, 4.0)).show(ctx, |ui| {
            egui::Frame::new()
                .fill(egui::Color32::from_gray(0x24))
                .stroke(egui::Stroke::new(1.0, egui::Color32::from_gray(0x50)))
                .inner_margin(egui::Margin::symmetric(18, 14))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let mut all = hidden.is_empty();
                    if tick_box(ui, &mut all, "Select All") {
                        hidden = if all { Vec::new() } else { Attribute::ALL.to_vec() };
                    }
                    for a in Attribute::ALL {
                        let mut on = !hidden.contains(&a);
                        if tick_box(ui, &mut on, a.label()) {
                            if on {
                                hidden.retain(|h| *h != a);
                            } else {
                                hidden.push(a);
                            }
                        }
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let ok = egui::Button::new(RichText::new("OK").color(egui::Color32::BLACK)).fill(egui::Color32::from_gray(0xf2)).min_size(egui::vec2(90.0, 26.0));
                        if ui.add(ok).clicked() {
                            done = Some(true);
                        }
                        if ui.add(egui::Button::new("Cancel").fill(egui::Color32::from_gray(0x33)).min_size(egui::vec2(80.0, 26.0))).clicked() {
                            done = Some(false);
                        }
                    });
                });
        });
        let clicked_away = area.response.clicked_elsewhere() && ctx.input(|i| i.pointer.any_pressed());
        match done {
            Some(true) => {
                hidden.sort_by_key(|a| *a as u8);
                self.prefs.hidden_attrs = hidden;
                self.save_prefs();
            }
            Some(false) => {}
            None if clicked_away || ctx.input(|i| i.key_pressed(egui::Key::Escape)) => {}
            None => self.attr_edit = Some((at, hidden)),
        }
    }

    /// rekordbox's playlist palette: four tabs above the list that hold playlists. Click a tab
    /// to open its playlist; drop tracks on it to add them; pick its playlist with ⊟ or drop a
    /// playlist from the tree onto it.
    /// The bar over the list, as the sidebar toolbar sets it: the Tag List or a bank of four
    /// palette playlists; ☰ opens it to show their tracks. A saved 1 (0.8.x's Request
    /// Catalog) shows the Tag List.
    fn palette_area(&mut self, ui: &mut egui::Ui) {
        let src = self.prefs.palette_src;
        if src >= 2 {
            self.palette_tabs(ui);
        } else {
            let (bar, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), Sense::click());
            let p = ui.painter();
            p.rect_filled(bar, 0.0, egui::Color32::from_gray(0x22));
            let ic = egui::pos2(bar.left() + 10.0, bar.center().y);
            // A list page: the Tag List.
            p.rect_stroke(egui::Rect::from_center_size(ic, egui::vec2(9.0, 11.0)), 1.0, egui::Stroke::new(1.1, theme::DIM), egui::StrokeKind::Inside);
            for k in 0..3 {
                let y = ic.y - 2.5 + k as f32 * 2.5;
                p.line_segment([egui::pos2(ic.x - 2.5, y), egui::pos2(ic.x + 2.5, y)], egui::Stroke::new(1.0, theme::DIM));
            }
            let text = format!("Tag List  ({}/100)", self.prefs.tag_list.len());
            p.text(egui::pos2(bar.left() + 22.0, bar.center().y), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(14.0), egui::Color32::from_gray(0xa8));
            if resp.on_hover_text("Open the Tag List").clicked() {
                self.set_view(View::TagList);
            }
            let hover = egui::DragAndDrop::has_payload_of_type::<DragTracks>(ui.ctx()) && ui.rect_contains_pointer(bar);
            if hover {
                ui.painter().rect_stroke(bar, 0.0, egui::Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
                if ui.input(|i| i.pointer.any_released()) {
                    if let Some(d) = egui::DragAndDrop::take_payload::<DragTracks>(ui.ctx()) {
                        self.add_to_tag_list(&d.0);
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
                let ids: Vec<u32> = self.prefs.tag_list.iter().copied().filter(|id| self.lib.track(*id).is_some()).collect();
                let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::hover());
                self.mini_list(ui, rect, "tag-list", &ids, MiniTarget::TagList, false);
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
        for id in ids {
            if !self.prefs.tag_list.contains(id) && self.prefs.tag_list.len() < 100 {
                self.prefs.tag_list.push(*id);
            }
        }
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
        let row_h = 16.0;
        let cols: &[(&str, f32)] = &[("#", 30.0), ("Track Title", 260.0), ("Artist", 160.0), ("Album", 160.0), ("Genre", 110.0), ("BPM", 60.0), ("Key", 50.0), ("Time", 50.0)];
        if !compact {
            let (hr, _) = child.allocate_exact_size(egui::vec2(rect.width(), 16.0), Sense::hover());
            child.painter().rect_filled(hr, 0.0, egui::Color32::from_gray(0x22));
            let mut x = hr.left() + 4.0;
            for (n, w) in cols {
                child.painter().text(egui::pos2(x, hr.center().y), egui::Align2::LEFT_CENTER, *n, egui::FontId::proportional(11.5), theme::DIM);
                x += w;
            }
        }
        egui::ScrollArea::vertical().id_salt(salt).auto_shrink([false, false]).show_rows(&mut child, row_h, ids.len(), |ui, range| {
            for i in range {
                let id = ids[i];
                let Some(t) = self.lib.track(id).cloned() else { continue };
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), Sense::click_and_drag());
                let selected = self.selection.contains(&id);
                if selected {
                    ui.painter().rect_filled(r, 0.0, theme::ROW_SELECTED);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, 0.0, egui::Color32::from_gray(0x2a));
                }
                let font = egui::FontId::proportional(12.5);
                if compact {
                    let art = egui::Rect::from_min_size(r.min, egui::vec2(row_h * 2.0, row_h));
                    if let Some(tex) = self.artwork_texture(ui.ctx(), id) {
                        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.25), egui::pos2(1.0, 0.75));
                        ui.painter().image(tex.id(), art, uv, egui::Color32::WHITE);
                    }
                    ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).text(egui::pos2(art.right() + 6.0, r.center().y), egui::Align2::LEFT_CENTER, t.display_title(), font, theme::TEXT);
                } else {
                    let mut x = r.left() + 4.0;
                    let vals = [
                        (i + 1).to_string(),
                        t.display_title(),
                        t.artist.clone(),
                        t.album.clone(),
                        t.genre.clone(),
                        crate::format_bpm(t.bpm),
                        t.key.clone(),
                        crate::format_time(t.duration_s),
                    ];
                    for ((_, w), v) in cols.iter().zip(vals) {
                        let clip = egui::Rect::from_min_max(egui::pos2(x, r.top()), egui::pos2(x + w - 6.0, r.bottom())).intersect(ui.clip_rect());
                        ui.painter().with_clip_rect(clip).text(egui::pos2(x, r.center().y), egui::Align2::LEFT_CENTER, v, font.clone(), theme::TEXT);
                        x += w;
                    }
                }
                if resp.clicked() {
                    self.selection.clear();
                    self.selection.insert(id);
                }
                if resp.double_clicked() {
                    load = Some(id);
                }
                if resp.drag_started() {
                    resp.dnd_set_drag_payload(DragTracks(vec![id]));
                }
                resp.context_menu(|ui| {
                    if ui.button("Load to Deck").clicked() {
                        load = Some(id);
                        ui.close();
                    }
                    let label = match target {
                        MiniTarget::TagList => "Remove from Tag List",
                        MiniTarget::Playlist(_) => "Remove from Playlist",
                    };
                    if ui.button(label).clicked() {
                        remove = Some(id);
                        ui.close();
                    }
                });
            }
        });
        // Drop tracks on the list to add them.
        let hovering = egui::DragAndDrop::has_payload_of_type::<DragTracks>(ui.ctx()) && ui.rect_contains_pointer(rect);
        if hovering {
            ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
            if ui.input(|i| i.pointer.any_released()) {
                if let Some(d) = egui::DragAndDrop::take_payload::<DragTracks>(ui.ctx()) {
                    match target {
                        MiniTarget::TagList => self.add_to_tag_list(&d.0),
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
        if let Some(id) = remove {
            match target {
                MiniTarget::TagList => {
                    self.prefs.tag_list.retain(|x| *x != id);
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
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 24.0), Sense::click());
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
                ui.painter().text(
                    egui::pos2(rect.left() + 18.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    name.unwrap_or_default(),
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
                if let Some(d) = resp.dnd_release_payload::<DragTracks>() {
                    if let Some(id) = pid {
                        add = Some((id, d.0.clone()));
                    }
                }
                if let Some(d) = resp.dnd_release_payload::<crate::DragNode>() {
                    if self.lib.playlists.iter().any(|p| p.id == d.0 && !p.is_folder) {
                        set = Some((k, Some(d.0)));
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
        if let Some((pid, ids)) = add {
            if let Some(p) = self.lib.playlist_mut(pid) {
                let n = ids.len();
                p.track_ids.extend(ids);
                self.status = format!("Added {n} track(s) to {}", p.name);
            }
            self.save();
        }
    }

    /// The narrow strip of panel buttons on the right edge, as in rekordbox: My Tag and
    /// Track Information.
    pub fn panel_strip(&mut self, ui: &mut egui::Ui) {
        // At the top, level with the palette tabs: show or hide the playlist palette.
        ui.add_space(4.0);
        ui.vertical_centered(|ui| {
            if view_icon(ui, ViewIcon::ArtList, self.prefs.show_palette).on_hover_text("Show/hide the playlist palette").clicked() {
                self.prefs.show_palette = !self.prefs.show_palette;
                self.save_prefs();
            }
        });
        // The other icons sit in the middle of the edge, beside the list, as in rekordbox: each
        // opens its panel beside the list (one at a time), the last one the sub browser.
        ui.add_space((ui.available_height() * 0.55).max(6.0));
        ui.vertical_centered(|ui| {
            for (side, glyph, tip) in [(Side::MyTag, "🏷", "My Tag"), (Side::Related, "⇄", "Related Tracks"), (Side::Info, "ℹ", "Information")] {
                let on = self.prefs.side == Some(side);
                let b = egui::Button::selectable(on, RichText::new(glyph).size(13.0)).min_size(egui::vec2(22.0, 22.0));
                if ui.add(b).on_hover_text(tip).clicked() {
                    self.prefs.side = if on { None } else { Some(side) };
                    self.save_prefs();
                }
            }
            let b = egui::Button::selectable(self.prefs.sub_browser, RichText::new("◧").size(13.0)).min_size(egui::vec2(22.0, 22.0));
            if ui.add(b).on_hover_text("Sub browser").clicked() {
                self.prefs.sub_browser = !self.prefs.sub_browser;
                self.prefs.sub_vertical = true;
                self.save_prefs();
            }
        });
    }

    /// Tracks that mix with the deck's track: BPM within 6 % (or half/double) and a key next
    /// to it on the Camelot wheel, closest BPM first.
    fn related_tracks(&self) -> Vec<u32> {
        let Some(base) = self.deck.track_id.and_then(|id| self.lib.track(id)) else { return Vec::new() };
        let key = camelot_num(&base.key);
        let mut v: Vec<(f32, u32)> = self
            .lib
            .tracks
            .iter()
            .filter(|t| t.id != base.id && t.bpm > 0.0 && base.bpm > 0.0)
            .filter_map(|t| {
                let d = [1.0f32, 0.5, 2.0].iter().map(|m| (t.bpm * m / base.bpm - 1.0).abs()).fold(f32::MAX, f32::min);
                let key_ok = match (key, camelot_num(&t.key)) {
                    (Some(a), Some(b)) => keys_match(a, b),
                    _ => false,
                };
                (d <= 0.06 && key_ok).then_some((d, t.id))
            })
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.into_iter().take(200).map(|x| x.1).collect()
    }

    /// The Related Tracks panel at the right.
    pub fn related_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Related Tracks").size(12.5).strong().color(theme::TEXT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(egui::Button::new(RichText::new("✕").color(theme::DIM)).frame(false)).clicked() {
                    self.prefs.side = None;
                    self.save_prefs();
                }
            });
        });
        let base = self.deck.track_id.and_then(|id| self.lib.track(id)).map(|t| (t.display_title(), t.bpm, t.key.clone()));
        let Some((title, bpm, key)) = base else {
            ui.label(RichText::new("Load a track to the deck to see tracks that mix with it.").color(theme::DIM).size(11.0));
            return;
        };
        ui.label(RichText::new(format!("{title} · {} BPM · {}", format_bpm(bpm), self.key_display(&key))).size(11.0).color(theme::DIM));
        ui.label(RichText::new("BPM ±6 %, compatible key").size(10.0).color(theme::DIM));
        ui.separator();
        let ids = self.related_tracks();
        let mut action = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if ids.is_empty() {
                ui.label(RichText::new("No matching tracks").color(theme::DIM));
            }
            for id in &ids {
                let Some(t) = self.lib.track(*id) else { continue };
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::click_and_drag());
                let selected = self.selection.contains(id);
                let p = ui.painter();
                if selected {
                    p.rect_filled(rect, 0.0, theme::ROW_SELECTED);
                } else if resp.hovered() {
                    p.rect_filled(rect, 0.0, egui::Color32::from_gray(0x1e));
                }
                let right = format!("{}  {}", format_bpm(t.bpm), self.key_display(&t.key));
                let rw = 80.0;
                let clip = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right() - rw, rect.bottom()));
                let pc = p.with_clip_rect(clip);
                pc.text(rect.left_top() + egui::vec2(6.0, 3.0), egui::Align2::LEFT_TOP, t.display_title(), egui::FontId::proportional(12.0), theme::TEXT);
                pc.text(rect.left_top() + egui::vec2(6.0, 17.0), egui::Align2::LEFT_TOP, &t.artist, egui::FontId::proportional(10.5), theme::DIM);
                p.text(egui::pos2(rect.right() - 6.0, rect.center().y), egui::Align2::RIGHT_CENTER, right, egui::FontId::proportional(11.0), theme::KEY_MATCH);
                if resp.double_clicked() {
                    action = Some(RowAction::Load(*id));
                } else if resp.clicked() {
                    action = Some(RowAction::Click { id: *id, cmd: false, shift: false });
                }
                if resp.drag_started() {
                    resp.dnd_set_drag_payload(DragTracks(vec![*id]));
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

}

/// Audio files in a folder that are not in the collection yet.
fn new_files_in(dir: &std::path::Path, lib: &rekordcraft_core::library::Library) -> Vec<std::path::PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .is_some_and(|e| rekordcraft_core::library::AUDIO_EXTENSIONS.contains(&e.as_str()))
        })
        .filter(|p| !lib.tracks.iter().any(|t| &t.path == p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_lookup_preserves_id_order_repetitions_and_first_match() {
        let tracks = [
            Track { id: 2, title: "first".into(), ..Track::default() },
            Track { id: 1, title: "other".into(), ..Track::default() },
            Track { id: 2, title: "second".into(), ..Track::default() },
        ];
        let titles: Vec<&str> = tracks_for_ids(&tracks, &[1, 2, 99, 2])
            .iter()
            .map(|t| t.title.as_str())
            .collect();
        assert_eq!(titles, ["other", "first", "first"]);
    }

    #[test]
    #[ignore = "timing comparison for a large collection"]
    fn collection_row_lookup_is_faster_than_linear_search_per_id() {
        use std::{hint::black_box, time::Instant};

        let tracks: Vec<_> = (0..20_000).map(|id| Track { id, ..Track::default() }).collect();
        let ids: Vec<_> = tracks.iter().map(|t| t.id).collect();
        let start = Instant::now();
        let baseline: Vec<_> = ids
            .iter()
            .filter_map(|id| black_box(&tracks).iter().find(|t| t.id == *id))
            .collect();
        black_box(baseline);
        let linear_search = start.elapsed();
        let start = Instant::now();
        black_box(tracks_for_ids(black_box(&tracks), black_box(&ids)));
        let indexed = start.elapsed();
        eprintln!("Row lookup took {indexed:?}, linear search per ID took {linear_search:?}");
        assert!(indexed * 4 < linear_search);
    }

    #[test]
    fn camelot_num_handles_unicode_keys() {
        assert_eq!(camelot_num("Am"), Some((8, 'A')));
        assert_eq!(camelot_num("B♭"), Some((6, 'B')));
        assert_eq!(camelot_num("ключ"), None);
        assert_eq!(camelot_num(""), None);
    }
}

#[test]
fn a_cell_edited_in_place_goes_in_as_a_track_edit() {
    let mut app = App::test_app();
    // A library of its own: applying an edit saves it.
    let dir = tempfile::tempdir().unwrap();
    app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
    app.prefs.settings.write_tags = false;
    let id = app.lib.add_track(Track { title: "Old".into(), year: 2020, ..Default::default() });
    let edit = |col, text: &str, keep| (InlineEdit { id, col, text: text.into(), focused: true, opened: 0.0, done: Some(keep) }, keep);
    let (ie, keep) = edit(Col::Title, "New", true);
    app.finish_inline_edit(ie, keep);
    assert_eq!(app.lib.track(id).unwrap().title, "New");
    let (ie, keep) = edit(Col::Artist, "Dropped", false);
    app.finish_inline_edit(ie, keep);
    assert_eq!(app.lib.track(id).unwrap().artist, "", "Escape drops the edit");
    let (ie, keep) = edit(Col::Year, "2024", true);
    app.finish_inline_edit(ie, keep);
    assert_eq!((app.lib.track(id).unwrap().year, app.lib.track(id).unwrap().title.as_str()), (2024, "New"), "only that field changes");
    assert!(Col::Title.editable() && Col::Bpm.editable() && !Col::Preview.editable());
}

#[test]
fn a_bpm_typed_in_the_list_retimes_the_grid_from_its_first_beat() {
    let mut app = App::test_app();
    let dir = tempfile::tempdir().unwrap();
    app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
    let id = app.lib.add_track(Track { bpm: 120.0, ..Default::default() });
    let mut a = rekordcraft_core::analysis::Analysis { duration_s: 60.0, bpm: 120.0, ..Default::default() };
    a.regrid(250.0, 120.0);
    a.beats[0].number = 3;
    app.lib.store_analysis(id, &a).unwrap();
    let typed = |app: &mut App, v: &str| app.finish_inline_edit(InlineEdit { id, col: Col::Bpm, text: v.into(), focused: true, opened: 0.0, done: Some(true) }, true);
    typed(&mut app, "125");
    let b = app.lib.load_analysis(id).unwrap();
    assert_eq!((b.beats[0].time_ms, b.beats[0].number, b.beats[0].tempo), (250, 3, 12500), "from the first beat, numbered as it was");
    assert_eq!(b.beats[1].time_ms, 730, "beats every 480 ms");
    assert_eq!(app.lib.track(id).unwrap().bpm, 125.0);
    typed(&mut app, "fast");
    typed(&mut app, "500");
    assert_eq!(app.lib.track(id).unwrap().bpm, 125.0, "not a BPM, or out of range: nothing changes");
    app.lib.track_mut(id).unwrap().grid_locked = true;
    typed(&mut app, "128");
    assert_eq!(app.lib.load_analysis(id).unwrap().beats[0].tempo, 12500, "a locked grid stays");
}

impl App {
    /// The My Tag panel beside the list, as rekordbox's: each category's tags with a box, ticked
    /// when every selected track has the tag; a click puts it on the selected tracks or takes it
    /// off. ⊕ makes a tag in that category.
    pub fn my_tag_side(&mut self, ui: &mut egui::Ui) {
        let sel: Vec<u32> = self.selection.iter().copied().collect();
        let mut toggle: Option<(u32, bool)> = None;
        let mut add_in: Option<u32> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for c in &self.lib.my_tags {
                let header = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.0), Sense::hover()).0;
                ui.painter().rect_filled(header, 0.0, egui::Color32::from_gray(0x24));
                ui.painter().text(header.left_center() + egui::vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, &c.name, egui::FontId::proportional(14.0), theme::DIM);
                for t in &c.tags {
                    let on = !sel.is_empty() && sel.iter().all(|id| self.lib.track(*id).is_some_and(|x| x.tags.contains(&t.id)));
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 0.0, egui::Color32::from_gray(0x2a));
                    }
                    let b = egui::Rect::from_center_size(r.left_center() + egui::vec2(16.0, 0.0), egui::vec2(12.0, 12.0));
                    ui.painter().rect_filled(b, 2.0, if on { theme::ACCENT } else { egui::Color32::from_gray(0x30) });
                    if on {
                        ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, "✓", egui::FontId::proportional(10.0), egui::Color32::WHITE);
                    }
                    ui.painter().text(r.left_center() + egui::vec2(30.0, 0.0), egui::Align2::LEFT_CENTER, &t.name, egui::FontId::proportional(14.5), theme::TEXT);
                    if resp.clicked() && !sel.is_empty() {
                        toggle = Some((t.id, !on));
                    }
                }
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new("⊕").size(13.0).color(theme::TEXT)).frame(false)).on_hover_text("New tag").clicked() {
                            add_in = Some(c.id);
                        }
                    });
                });
            }
        });
        if let Some((tag, on)) = toggle {
            self.lib.set_tag(&sel, tag, on);
            self.save();
        }
        if let Some(cat) = add_in {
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

    /// The Information panel beside the list, as rekordbox's: Brief (artwork and the file),
    /// Information (the fields, edited in place; a field goes in when it loses the keyboard) and
    /// Artwork, for the selected track.
    pub fn info_side(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 12.0) / 3.0;
            for (i, name) in ["Brief", "Information", "Artwork"].iter().enumerate() {
                let on = self.info_tab == i as u8;
                let b = egui::Button::new(RichText::new(*name).size(13.0).color(if on { egui::Color32::WHITE } else { theme::DIM }))
                    .fill(if on { theme::ACCENT } else { egui::Color32::from_gray(0x26) })
                    .min_size(egui::vec2(w, 22.0));
                if ui.add(b).clicked() {
                    self.info_tab = i as u8;
                }
            }
        });
        ui.add_space(6.0);
        let id = if self.selection.len() == 1 { self.selection.iter().next().copied() } else { None };
        let Some(id) = id.filter(|id| self.lib.track(*id).is_some()) else {
            self.info_edit = None;
            ui.label(RichText::new("Select a track.").color(theme::DIM));
            return;
        };
        if self.info_edit.as_ref().is_none_or(|e| e.ids != [id]) {
            self.info_edit = self.editor_for(vec![id]);
            self.info_bpm = self.lib.track(id).map(|t| format!("{:.2}", t.bpm)).unwrap_or_default();
        }
        match self.info_tab {
            0 => self.info_brief(ui, id),
            1 => self.info_form(ui, id),
            _ => {
                if let Some(tex) = self.artwork_texture(ui.ctx(), id) {
                    let side = ui.available_width().min(ui.available_height() - 20.0).max(60.0);
                    ui.vertical_centered(|ui| {
                        ui.add_space(20.0);
                        ui.add(egui::Image::new(&tex).fit_to_exact_size(egui::vec2(side * 0.8, side * 0.8)));
                    });
                } else {
                    ui.label(RichText::new("No artwork").color(theme::DIM));
                }
            }
        }
    }

    fn info_brief(&mut self, ui: &mut egui::Ui, id: u32) {
        let tex = self.artwork_texture(ui.ctx(), id);
        let Some(t) = self.lib.track(id) else { return };
        ui.horizontal(|ui| {
            match &tex {
                Some(tex) => {
                    ui.add(egui::Image::new(tex).fit_to_exact_size(egui::vec2(110.0, 110.0)));
                }
                None => {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(110.0, 110.0), Sense::hover());
                    ui.painter().rect_filled(r, 2.0, egui::Color32::from_gray(0x22));
                }
            }
            ui.vertical(|ui| {
                for (k, v) in [("Track Title", t.display_title()), ("Artist", t.artist.clone()), ("Album", t.album.clone())] {
                    ui.label(RichText::new(k).size(11.0).color(theme::DIM));
                    ui.label(RichText::new(v).size(14.0).color(theme::TEXT));
                }
            });
        });
        ui.add_space(8.0);
        let rows = [
            ("Time", crate::format_time(t.duration_s)),
            ("File Type", rekordcraft_core::library::extension(&t.path).to_uppercase()),
            ("Size", format!("{:.1} MB", t.file_size as f64 / 1_048_576.0)),
            ("Date Added", t.date_added.clone()),
            ("Sample Rate", format!("{} Hz", t.sample_rate)),
            ("Bitrate", format!("{} kbps", t.bitrate)),
            ("Location", t.path.display().to_string()),
        ];
        egui::Grid::new("info-brief").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
            for (k, v) in rows {
                ui.label(RichText::new(k).color(theme::DIM));
                ui.add(egui::Label::new(RichText::new(v).color(theme::TEXT)).truncate());
                ui.end_row();
            }
        });
    }

    fn info_form(&mut self, ui: &mut egui::Ui, id: u32) {
        let Some(mut ed) = self.info_edit.take() else { return };
        let mut apply = false;
        let mut bpm_done = false;
        let mut bpm = std::mem::take(&mut self.info_bpm);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // A field goes in when it loses the keyboard (Enter, Tab or a click elsewhere).
            let field = |ui: &mut egui::Ui, name: &str, v: &mut String| -> bool {
                ui.label(RichText::new(name).size(11.5).color(theme::DIM));
                ui.add(egui::TextEdit::singleline(v).desired_width(f32::INFINITY)).lost_focus()
            };
            apply |= field(ui, "Track Title", &mut ed.title);
            apply |= field(ui, "Artist", &mut ed.artist);
            apply |= field(ui, "Album", &mut ed.album);
            ui.columns(2, |c| {
                c[0].label(RichText::new("Year").size(11.5).color(theme::DIM));
                if c[0].add(egui::TextEdit::singleline(&mut ed.year)).lost_focus() {
                    apply = true;
                }
                c[1].label(RichText::new("BPM").size(11.5).color(theme::DIM));
                if c[1].add(egui::TextEdit::singleline(&mut bpm)).lost_focus() {
                    bpm_done = true;
                }
            });
            apply |= field(ui, "Key", &mut ed.key);
            apply |= field(ui, "Composer", &mut ed.composer);
            apply |= field(ui, "Comments", &mut ed.comment);
            apply |= field(ui, "Remixer", &mut ed.remixer);
            apply |= field(ui, "Label", &mut ed.label);
            apply |= field(ui, "Genre", &mut ed.genre);
            ui.label(RichText::new("Rating").size(11.5).color(theme::DIM));
            let w = ui.available_width();
            ui.allocate_ui(egui::vec2(w, 20.0), |ui| {
                if let Some(n) = stars(ui, ed.rating, None) {
                    ed.rating = if n == ed.rating { 0 } else { n };
                    apply = true;
                }
            });
            ui.label(RichText::new("Color").size(11.5).color(theme::DIM));
            ui.horizontal(|ui| {
                for c in 0..=8u8 {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::click());
                    let fill = if c == 0 { egui::Color32::from_gray(60) } else { theme::track_color(c) };
                    ui.painter().rect_filled(r.shrink(2.0), 2.0, fill);
                    if ed.color == c {
                        ui.painter().rect_stroke(r, 2.0, egui::Stroke::new(1.5, egui::Color32::WHITE), egui::StrokeKind::Inside);
                    }
                    if resp.clicked() {
                        ed.color = c;
                        apply = true;
                    }
                }
            });
        });
        let changed = self.editor_for(vec![id]).is_some_and(|now| {
            (now.title, now.artist, now.album, now.genre, now.label, now.remixer, now.composer, now.key, now.comment, now.year, now.rating, now.color)
                != (ed.title.clone(), ed.artist.clone(), ed.album.clone(), ed.genre.clone(), ed.label.clone(), ed.remixer.clone(), ed.composer.clone(), ed.key.clone(), ed.comment.clone(), ed.year.clone(), ed.rating, ed.color)
        });
        if apply && changed {
            self.apply_track_edit(ed.clone());
        }
        let bpm_now = self.lib.track(id).map(|t| format!("{:.2}", t.bpm)).unwrap_or_default();
        if bpm_done && bpm.trim() != bpm_now {
            self.set_track_bpm(id, &bpm);
            bpm = self.lib.track(id).map(|t| format!("{:.2}", t.bpm)).unwrap_or_default();
        }
        self.info_bpm = bpm;
        self.info_edit = Some(ed);
    }
}

