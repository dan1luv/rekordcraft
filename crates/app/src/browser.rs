//! Track browser: configurable columns, sorting, search, selection, drag to playlists,
//! context menu and the track information editor.

use eframe::egui::{self, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use rekordcraft_core::export::ExportRequest;
use rekordcraft_core::library::Track;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::HashMap;

mod cover;
mod info;
mod strip;
pub(crate) use strip::RelatedOptions;
mod palette;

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
    Size,
    DiscNumber,
    AlbumArtist,
    TrackNumber,
    Composer,
    Lyricist,
    MixName,
    OriginalArtist,
    ReleaseDate,
    SampleRate,
    BitDepth,
    FileName,
    Location,
    DateCreated,
    /// Hot Cue Auto Load is on for the track.
    HotCue,
    Publish,
    Message,
    DjPlayCount,
    /// The artwork list's "short info": title over artist, BPM and key (not in the column menu).
    Info,
}

impl Col {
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
            Col::FileType => "File Type",
            Col::DateAdded => "Date Added",
            Col::MyTag => "My Tag",
            Col::Size => "Size",
            Col::DiscNumber => "Disc number",
            Col::AlbumArtist => "Album Artist",
            Col::TrackNumber => "Track number",
            Col::Composer => "Composer",
            Col::Lyricist => "Lyricist",
            Col::MixName => "Mix Name",
            Col::OriginalArtist => "Original Artist",
            Col::ReleaseDate => "Release Date",
            Col::SampleRate => "Sample Rate",
            Col::BitDepth => "Bitdepth",
            Col::FileName => "File Name",
            Col::Location => "Location",
            Col::DateCreated => "Date Created",
            Col::HotCue => "Hot Cue",
            Col::Publish => "Publish track information",
            Col::Message => "Message",
            Col::DjPlayCount => "DJ Play Count",
            Col::Info => "Summary",
        }
    }

    /// Whether Auto-fit can change the width (fixed-width columns keep theirs).
    fn fits(self) -> bool {
        !matches!(self, Col::Index | Col::Color | Col::Preview | Col::Rating | Col::Artwork)
    }

    pub(crate) fn menu_name(self) -> &'static str {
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
            id::MY_TAG => Col::MyTag,
            id::SIZE => Col::Size,
            id::DISC_NUMBER => Col::DiscNumber,
            id::ALBUM_ARTIST => Col::AlbumArtist,
            id::TRACK_NUMBER => Col::TrackNumber,
            id::COMPOSER => Col::Composer,
            id::LYRICIST => Col::Lyricist,
            id::MIX_NAME => Col::MixName,
            id::ORIGINAL_ARTIST => Col::OriginalArtist,
            id::RELEASE_DATE => Col::ReleaseDate,
            id::SAMPLE_RATE => Col::SampleRate,
            id::BIT_DEPTH => Col::BitDepth,
            id::FILE_NAME => Col::FileName,
            id::LOCATION => Col::Location,
            id::DATE_CREATED => Col::DateCreated,
            id::HOT_CUE => Col::HotCue,
            id::PUBLISH => Col::Publish,
            id::MESSAGE => Col::Message,
            id::DJ_PLAY_COUNT => Col::DjPlayCount,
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
            Col::Preview => Column::exact(169.0),
            Col::Artwork => Column::initial(74.0).at_least(18.0),
            Col::Title => Column::initial(298.0).at_least(80.0).clip(true),
            Col::Artist | Col::Album => Column::initial(122.0).at_least(50.0).clip(true),
            Col::Comment => Column::initial(113.0).at_least(50.0).clip(true),
            Col::Genre | Col::Label | Col::Remixer => Column::initial(110.0).at_least(40.0).clip(true),
            Col::Bpm => Column::initial(74.0).at_least(40.0),
            Col::Key => Column::initial(122.0).at_least(30.0),
            Col::Time => Column::initial(74.0).at_least(36.0),
            Col::Rating => Column::exact(84.0),
            Col::Year => Column::initial(44.0).at_least(30.0),
            Col::Bitrate => Column::initial(64.0).at_least(40.0),
            Col::FileType => Column::initial(46.0).at_least(30.0),
            Col::DateAdded => Column::initial(122.0).at_least(50.0),
            Col::MyTag => Column::initial(160.0).at_least(50.0).clip(true),
            // rekordbox's own widths.
            Col::HotCue => Column::initial(79.0).at_least(30.0).clip(true),
            Col::Size => Column::initial(80.0).at_least(30.0).clip(true),
            Col::DiscNumber | Col::SampleRate => Column::initial(105.0).at_least(30.0).clip(true),
            Col::DjPlayCount => Column::initial(114.0).at_least(30.0).clip(true),
            Col::TrackNumber => Column::initial(115.0).at_least(30.0).clip(true),
            Col::AlbumArtist | Col::Composer | Col::Lyricist | Col::MixName | Col::OriginalArtist | Col::ReleaseDate | Col::BitDepth | Col::FileName | Col::Location | Col::DateCreated | Col::Message => Column::initial(128.0).at_least(30.0).clip(true),
            Col::Publish => Column::initial(135.0).at_least(30.0).clip(true),
            Col::Info => Column::initial(140.0).at_least(60.0).clip(true),
        }
    }

    pub(crate) fn text(self, t: &Track, app: &App) -> String {
        let number = |n: u32| if n > 0 { n.to_string() } else { String::new() };
        let on = |on: bool| if on { "On".to_owned() } else { String::new() };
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
            Col::Time => format!("{:0>5}", format_time(t.duration_s.floor())),
            Col::Comment => t.comment.clone(),
            Col::Year => if t.year > 0 { t.year.to_string() } else { String::new() },
            Col::Bitrate => if t.bitrate > 0 { format!("{} kbps", t.bitrate) } else { String::new() },
            Col::FileType => rekordcraft_core::library::extension(&t.path).to_uppercase(),
            Col::DateAdded => t.date_added.clone(),
            Col::MyTag => t.tags.iter().filter_map(|g| app.lib.tag_name(*g)).collect::<Vec<_>>().join(", "),
            Col::Size => if t.file_size > 0 { format!("{:.1} MB", t.file_size as f64 / 1_048_576.0) } else { String::new() },
            Col::DiscNumber => number(t.disc_number.into()),
            Col::AlbumArtist => t.album_artist.clone(),
            Col::TrackNumber => number(t.track_number),
            Col::Composer => t.composer.clone(),
            Col::Lyricist => t.lyricist.clone(),
            Col::MixName => t.mix_name.clone(),
            Col::OriginalArtist => t.original_artist.clone(),
            Col::ReleaseDate => t.release_date.clone(),
            Col::SampleRate => if t.sample_rate > 0 { format!("{} Hz", t.sample_rate) } else { String::new() },
            Col::BitDepth => number(t.bit_depth.into()),
            Col::FileName => t.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            Col::Location => t.path.display().to_string(),
            Col::DateCreated => t.date_created.clone(),
            Col::HotCue => on(t.hot_cue_auto_load),
            Col::Publish => on(t.publish_track_info),
            Col::Message => t.message.clone(),
            Col::DjPlayCount => t.dj_play_count.to_string(),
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
            Col::Size => a.file_size.cmp(&b.file_size),
            Col::DiscNumber => a.disc_number.cmp(&b.disc_number),
            Col::AlbumArtist => s(&a.album_artist, &b.album_artist),
            Col::TrackNumber => a.track_number.cmp(&b.track_number),
            Col::Composer => s(&a.composer, &b.composer),
            Col::Lyricist => s(&a.lyricist, &b.lyricist),
            Col::MixName => s(&a.mix_name, &b.mix_name),
            Col::OriginalArtist => s(&a.original_artist, &b.original_artist),
            Col::ReleaseDate => a.release_date.cmp(&b.release_date),
            Col::SampleRate => a.sample_rate.cmp(&b.sample_rate),
            Col::BitDepth => a.bit_depth.cmp(&b.bit_depth),
            Col::FileName => s(&a.path.file_name().unwrap_or_default().to_string_lossy(), &b.path.file_name().unwrap_or_default().to_string_lossy()),
            Col::Location => s(&a.path.to_string_lossy(), &b.path.to_string_lossy()),
            Col::DateCreated => a.date_created.cmp(&b.date_created),
            Col::HotCue => a.hot_cue_auto_load.cmp(&b.hot_cue_auto_load),
            Col::Publish => a.publish_track_info.cmp(&b.publish_track_info),
            Col::Message => s(&a.message, &b.message),
            Col::DjPlayCount => a.dj_play_count.cmp(&b.dj_play_count),
            Col::Info => s(&a.display_title(), &b.display_title()),
        }
    }

    pub(crate) fn right_aligned(self) -> bool {
        use Col::*;
        matches!(self, Index | Bpm | Time | Year | Bitrate | Size | DiscNumber | TrackNumber | SampleRate | BitDepth | DjPlayCount)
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

/// Keys that mix with the loaded track, lit green in the Key column. `range` is rekordbox's
/// Traffic Light setting: 1 the same key, 2 its relative one too, 3 also the neighbours on the
/// Camelot wheel with the same letter, 4 with either letter.
fn keys_match(a: (u8, char), b: (u8, char), range: u8) -> bool {
    let near = matches!((i16::from(a.0) - i16::from(b.0)).rem_euclid(12), 1 | 11);
    match range {
        1 => a == b,
        2 => a.0 == b.0,
        3 => a.0 == b.0 || (near && a.1 == b.1),
        _ => a.0 == b.0 || near,
    }
}

/// Height of a track row and of the header, as dense as rekordbox's list.
pub(crate) const ROW_H: f32 = 20.0;
/// Row height of the artwork list (rekordbox's second view button).
const TALL_ROW_H: f32 = 40.0;

/// The artwork list's columns, as rekordbox shows them.
const ARTWORK_COLS: [Col; 8] = [Col::Preview, Col::Artwork, Col::Info, Col::Album, Col::Genre, Col::Rating, Col::Time, Col::DateAdded];

/// rekordbox's grey column header with a separator on the right.
/// The pictures of the four view buttons of the browser header.
#[derive(Clone, Copy)]
enum ViewIcon {
    Palette,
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
    let (r, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::click());
    let p = ui.painter();
    let stroke = if on { egui::Color32::from_rgb(0x14, 0x73, 0xe9) } else if resp.hovered() { egui::Color32::from_gray(0x90) } else { egui::Color32::from_gray(0x64) };
    p.rect_filled(r, 1.0, if on && matches!(icon, ViewIcon::Palette) { theme::ACCENT } else { theme::BG });
    p.rect_stroke(r, 2.0, egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    let w = egui::Color32::WHITE;
    let c = r.center();
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| egui::Rect::from_min_max(c + egui::vec2(x0, y0), c + egui::vec2(x1, y1));
    match icon {
        ViewIcon::List => {
            for k in 0..4 {
                let y = -5.0 + k as f32 * 2.7;
                p.rect_filled(rect(-5.0, y, -3.0, y + 1.8), 0.0, w);
                p.rect_filled(rect(-2.2, y, 5.0, y + 1.8), 0.0, w);
            }
        }
        ViewIcon::ArtList | ViewIcon::Palette => {
            for k in 0..3 {
                let y = -4.5 + k as f32 * 3.9;
                p.rect_filled(rect(-5.0, y, -3.0, y + 2.2), 0.0, w);
                p.rect_filled(rect(-2.0, y, 5.0, y + 2.2), 0.0, w);
            }
        }
        ViewIcon::Category => {
            for x in [-5.0, -1.0, 3.0] {
                p.rect_filled(rect(x, -5.0, x + 2.0, 5.0), 0.0, w);
            }
        }
        ViewIcon::Filter => {
            p.rect_filled(rect(-5.0, -5.0, -3.0, 5.0), 0.0, w);
            p.rect_filled(rect(-1.5, -5.0, 5.0, 5.0), 0.0, w);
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
const PREVIEW_GUTTER: f32 = 26.0;

/// Where the waveform sits in a Preview cell.
pub(crate) fn preview_wave_rect(cell: egui::Rect) -> egui::Rect {
    // The wave keeps the height it had in 16-point rows, centred in the taller rows rekordbox
    // has (20): stretched to the whole row it turned into thick blocks under the cue letters.
    let h = (cell.height() - 3.0).min(PREVIEW_WAVE_H);
    egui::Rect::from_min_max(egui::pos2(cell.left() + PREVIEW_GUTTER, cell.center().y - h / 2.0), egui::pos2(cell.right() - 3.0, cell.center().y + h / 2.0))
}

/// The list's preview wave height.
const PREVIEW_WAVE_H: f32 = 13.0;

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
    p.text(egui::pos2(r.left(), cy), egui::Align2::LEFT_CENTER, "★", egui::FontId::proportional(10.0), egui::Color32::WHITE);
    if !t.analyzed {
        p.text(egui::pos2(r.left() + 2.0, cy), egui::Align2::LEFT_CENTER, "?", theme::bold(11.0), grey);
    }
    let x = r.left() + 10.0;
    if let Some(n) = perf_deck {
        // Performance mode, as rekordbox: the number of the deck the track is in, green.
        p.text(egui::pos2(x + 3.0, cy), egui::Align2::LEFT_CENTER, n.to_string(), theme::bold(10.0), LOADED_GREEN);
    } else if in_deck {
        p.text(egui::pos2(x, cy), egui::Align2::LEFT_CENTER, "▶", egui::FontId::proportional(9.0), grey);
    } else if previewing {
        p.text(egui::pos2(x, cy), egui::Align2::LEFT_CENTER, "♪", egui::FontId::proportional(10.0), egui::Color32::WHITE);
    } else if !t.cues.is_empty() {
        // Clipped by the column, as rekordbox's CUE mark is.
        p.with_clip_rect(r).text(egui::pos2(x, cy), egui::Align2::LEFT_CENTER, "CUE", egui::FontId::proportional(7.5), grey);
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
            let y = r.top() + 1.5;
            p.add(egui::Shape::convex_polygon(
                vec![egui::pos2(x - 2.5, y), egui::pos2(x + 2.5, y), egui::pos2(x, y + 3.5)],
                crate::waveform::own_color(c).unwrap_or(egui::Color32::from_rgb(0xe8, 0x20, 0x20)),
                egui::Stroke::NONE,
            ));
        }
        let mut hot: Vec<&rekordcraft_core::anlz::Cue> = cues.iter().filter(|c| c.hot_cue > 0).collect();
        hot.sort_by_key(|c| c.hot_cue);
        let side = (cell.height() * 0.35).clamp(5.0, 7.0);
        for c in hot {
            let color = crate::waveform::cue_color(c);
            let x = x_of(c.time_ms);
            if let Some(end) = c.loop_end_ms {
                let bar = egui::Rect::from_min_max(egui::pos2(x, r.bottom() - 1.5), egui::pos2(x_of(end).max(x + 2.0), r.bottom()));
                p.rect_filled(bar, 0.0, color);
            }
            let tag = egui::Rect::from_min_size(egui::pos2(x - side / 2.0, r.top() + 0.5), egui::vec2(side, side));
            p.rect_filled(tag, 0.0, color);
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
        use Col::*;
        matches!(
            self,
            Title | Artist | Album | Genre | Label | Remixer | Comment | Year | Key | Bpm | AlbumArtist | Composer | Lyricist | OriginalArtist | ReleaseDate | TrackNumber | DiscNumber | DjPlayCount
        )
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
    Sampler,
    Info,
    /// PERFORMANCE only.
    Automix,
}

/// Track information being edited in the Info window.
#[derive(Clone)]
pub struct TrackEdit {
    ids: Vec<u32>,
    title: String,
    artist: String,
    album: String,
    album_artist: String,
    original_artist: String,
    lyricist: String,
    release_date: String,
    dj_play_count: String,
    hot_cue_auto_load: bool,
    track_number: String,
    disc_number: String,
    genre: String,
    label: String,
    remixer: String,
    composer: String,
    key: String,
    comment: String,
    year: String,
    rating: u8,
    color: u8,
    /// Only changed fields are applied by the side panel and multi-track editor.
    touched: Vec<&'static str>,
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
    AddToAutomix,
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
    AutoRelocate,
    RemoveFromPlaylist,
    RemoveFromCollection,
    Reorder { before: Option<u32>, ids: Vec<u32> },
}

impl RowAction {
    /// Changes tracks or lists: refused under Library Protection.
    fn edits(&self) -> bool {
        matches!(
            self,
            RowAction::AddTo(_)
                | RowAction::AddToBank(_)
                | RowAction::NewPlaylistWithSelection
                | RowAction::SetColor(_)
                | RowAction::SetRating(..)
                | RowAction::SetRatingSelected(_)
                | RowAction::SetTrackType(_)
                | RowAction::Tag(..)
                | RowAction::Relocate(_)
                | RowAction::AutoRelocate
                | RowAction::RemoveFromPlaylist
                | RowAction::RemoveFromCollection
                | RowAction::Reorder { .. }
        )
    }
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

/// The gain of the Preview Volume slider at `x` (0–1): points read off rekordbox's own taper.
fn preview_gain(x: f32) -> f32 {
    const POINTS: [(f32, f32); 8] = [(0.0, 0.0), (0.05, 0.0053), (0.1, 0.0227), (0.2, 0.0937), (0.75, 0.591), (0.8, 0.641), (0.9, 0.834), (1.0, 1.0)];
    let x = x.clamp(0.0, 1.0);
    let k = POINTS.partition_point(|p| p.0 < x).clamp(1, POINTS.len() - 1);
    let ((x0, y0), (x1, y1)) = (POINTS[k - 1], POINTS[k]);
    y0 + (y1 - y0) * (x - x0) / (x1 - x0)
}

#[test]
fn preview_volume_works_in_performance_only() {
    assert_eq!((preview_gain(0.0), preview_gain(1.0)), (0.0, 1.0));
    assert!((preview_gain(0.5) - 0.367).abs() < 0.003, "rekordbox's default, -8.7 dB");
    assert!((0..100).all(|i| preview_gain(i as f32 / 100.0) < preview_gain((i + 1) as f32 / 100.0)));
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = crate::App::test_app();
    let volume = |app: &mut App| {
        app.poll_preview();
        app.preview.controls().volume.get() as f32
    };
    assert!((volume(&mut app) - preview_gain(0.5)).abs() < 1e-6);
    app.prefs.settings.preview_volume = 1.0;
    assert_eq!(volume(&mut app), 1.0);
    app.prefs.settings.preview_volume = 0.1;
    app.prefs.mode = crate::perform::Mode::Export;
    assert_eq!(volume(&mut app), 1.0, "EXPORT plays it at full level");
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
fn shift_arrow_extends_and_shrinks_from_the_anchor() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = crate::App::test_app();
    let rows = [1, 2, 3, 4];
    app.apply_row_action(RowAction::Click { id: 2, cmd: false, shift: false }, &rows, None);
    let ctx = egui::Context::default();
    for (key, expected) in [(egui::Key::ArrowDown, vec![2, 3]), (egui::Key::ArrowDown, vec![2, 3, 4]), (egui::Key::ArrowUp, vec![2, 3]), (egui::Key::ArrowUp, vec![2]), (egui::Key::ArrowUp, vec![1, 2])] {
        let modifiers = egui::Modifiers::SHIFT;
        let input = egui::RawInput { events: vec![egui::Event::ModifiersChanged(modifiers), egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }, egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers }], ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| {
            let mut actions = Vec::new();
            app.keyboard(ui, &rows, None, &mut actions);
            for action in actions {
                app.apply_row_action(action, &rows, None);
            }
        });
        output.textures_delta.clear();
        assert_eq!(app.selected_ids(&rows), expected);
        assert_eq!(app.anchor, Some(2));
    }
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
        let performance = self.prefs.mode == crate::perform::Mode::Performance;
        self.preview.set_volume(if performance { preview_gain(self.prefs.settings.preview_volume) } else { 1.0 });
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
    pub(crate) fn matches(&self, app: &App, t: &Track, q: &str) -> bool {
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
    /// The tracks of a playlist, or of every playlist in a folder.
    pub(crate) fn playlist_ids(&self, pid: u32) -> Vec<u32> {
        self.lib
            .playlists
            .iter()
            .find(|p| p.id == pid)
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
            .unwrap_or_default()
    }

    pub(crate) fn view_ids(&self) -> Vec<u32> {
        match &self.view {
            View::Playlist(pid) => self.playlist_ids(*pid),
            View::History(hid) => {
                let mut seen = std::collections::HashSet::new();
                self.lib
                    .history
                    .iter()
                    .find(|h| h.id == *hid)
                    .map(|h| h.track_ids.iter().copied().filter(|id| seen.insert(*id)).collect())
                    .unwrap_or_default()
            }
            View::Category(c, Some(v)) => self.lib.collection().filter(|t| c.value(t) == *v).map(|t| t.id).collect(),
            View::Folder(dir) => self.lib.tracks.iter().filter(|t| t.path.parent() == Some(dir.as_path())).map(|t| t.id).collect(),
            View::TagList => self.prefs.tag_list.iter().copied().filter(|id| self.lib.track(*id).is_some()).collect(),
            View::Related(_) | View::Suggestion(_) => self.ranked_ids(),
            View::Captures => self.lib.tracks.iter().filter(|t| t.capture).map(|t| t.id).collect(),
            View::Missing => self.lib.tracks.iter().filter(|t| self.missing.contains(&t.id)).map(|t| t.id).collect(),
            View::Duplicates => self.dupes.iter().flatten().copied().filter(|id| self.lib.track(*id).is_some()).collect(),
            _ => self.lib.collection().map(|t| t.id).collect(),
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
    pub(crate) fn search_box(&mut self, ui: &mut egui::Ui, width: f32) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 24.0), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(6.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = 3.0;
        let glass = ui.allocate_exact_size(egui::vec2(12.0, 14.0), Sense::hover()).0.center();
        let stroke = egui::Stroke::new(1.3, egui::Color32::from_gray(0x56));
        ui.painter().circle_stroke(glass - egui::vec2(1.5, 1.5), 3.5, stroke);
        ui.painter().line_segment([glass + egui::vec2(1.0, 1.0), glass + egui::vec2(5.0, 5.0)], stroke);
        let opts = egui::Button::new(RichText::new("▼").size(8.0).color(theme::DIM)).frame(false);
        let mut fields = self.prefs.search_fields;
        let mut changed = false;
        egui::containers::menu::MenuButton::from_button(opts).ui(ui, |ui| changed = fields.menu(ui));
        if changed {
            self.prefs.search_fields = fields;
            self.save_prefs();
        }
        let field_id = ui.make_persistent_id("track-search");
        let focused = ui.memory(|m| m.has_focus(field_id));
        let clear_w = if self.search.is_empty() { 0.0 } else { 22.0 };
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .id(field_id)
                .hint_text(RichText::new(if focused { "" } else { "Search within this track list" }).color(egui::Color32::from_gray(0x56)))
                .frame(egui::Frame::NONE)
                .font(egui::FontId::proportional(11.5))
                .desired_width((ui.available_width() - clear_w).max(10.0)),
        );
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.search.clear();
        }
        let ctrl_f = self.has_keys() && std::mem::take(&mut self.focus_search);
        if ctrl_f || (self.has_keys() && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F))) {
            r.request_focus();
        }
        if r.has_focus() {
            ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
        }
        if !self.search.is_empty() {
            let (button, response) = ui.allocate_exact_size(egui::vec2(14.0, 18.0), Sense::click());
            let c = button.center();
            ui.painter().circle_filled(c, 5.5, theme::DIM);
            for y in [-2.5, 2.5] {
                let d = egui::vec2(2.5, y);
                ui.painter().line_segment([c - d, c + d], egui::Stroke::new(1.0, theme::DECK));
            }
            if response.on_hover_text("Clear").clicked() {
                self.search.clear();
                r.request_focus();
            }
        }
    }

    fn view_title(&self) -> String {
        match &self.view {
            View::Collection => "Collection".into(),
            View::Category(c, None) => c.name().into(),
            View::Category(_, Some(v)) if v.is_empty() => "(none)".into(),
            View::Category(_, Some(v)) => v.clone(),
            View::Playlist(pid) => self.lib.playlists.iter().find(|p| p.id == *pid).map(|p| p.name.clone()).unwrap_or_default(),
            View::History(hid) => self.lib.history.iter().find(|h| h.id == *hid).map(|h| h.name.clone()).unwrap_or_default(),
            View::Device(d) => d.display().to_string(),
            View::Folder(d) => d.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| d.display().to_string()),
            View::TagList => "Tag List".into(),
            View::Bank(b) => self.lib.hot_cue_banks.iter().find(|x| x.id == *b).map(|x| x.name.clone()).unwrap_or_default(),
            View::Related(id) => self.related(id).map(|l| l.name.clone()).unwrap_or_default(),
            View::Suggestion(mode) => mode.name().into(),
            View::Captures => "Capture".into(),
            View::Missing => "Missing files".into(),
            View::Duplicates => "Duplicates".into(),
            View::AppleMusic(_) => "Apple Music".into(),
            View::Itunes(_) => "iTunes".into(),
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

        // Header: view name, counts, search box.
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.horizontal(|ui| {
            ui.set_height(26.0);
            ui.spacing_mut().item_spacing.x = 0.0;
            // As rekordbox: the view's name in a dark box, with ⇅ at its right end.
            let suffix = if rows.len() == 1 { "Track" } else { "Tracks" };
            let title = format!("{} ({} {suffix})", self.view_title(), rows.len());
            let available = ui.available_width();
            let compact = self.in_sub || available < 530.0;
            let title_width = if compact { (available * 0.27).min(180.0) } else { (available - if self.view.ranked() { 740.0 } else { 510.0 }).clamp(80.0, 340.0) };
            let (bx, _) = ui.allocate_exact_size(egui::vec2(title_width, 26.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(bx, 0.0, theme::BG);
            p.rect_stroke(bx, 0.0, egui::Stroke::new(1.0, egui::Color32::from_gray(0x2c)), egui::StrokeKind::Inside);
            let clip = egui::Rect::from_min_max(bx.min, bx.right_bottom() - egui::vec2(30.0, 0.0));
            p.with_clip_rect(clip).text(egui::pos2(bx.left() + 10.0, bx.center().y), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(14.5), theme::TEXT);
            if !self.selection.is_empty() && !self.in_sub {
                let ac = egui::pos2(bx.right() - 51.0, bx.center().y);
                for d in [-1.0f32, 1.0] {
                    let tip = ac + egui::vec2(0.0, 7.0 * d);
                    for dx in [-4.0, 4.0] {
                        p.line_segment([tip, tip + egui::vec2(dx, -4.0 * d)], egui::Stroke::new(1.4, theme::DIM));
                    }
                }
            }
            if let Some(pid) = self.smart_view() {
                if self.smart_edit.is_none() && !self.in_sub && ui.small_button("⚙ Edit conditions").clicked() && !self.protected() {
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
                ui.add_space(20.0);
                if compact {
                    let width = ui.available_width();
                    let icons = width >= 176.0;
                    self.search_box(ui, (width - if icons { 68.0 } else { 0.0 }).clamp(74.0, 210.0));
                    if icons {
                        for (icon, art) in [(ViewIcon::ArtList, true), (ViewIcon::List, false)] {
                            if view_icon(ui, icon, self.prefs.artwork_view == art).clicked() {
                                self.prefs.artwork_view = art;
                                self.save_prefs();
                            }
                        }
                    }
                    return;
                }
                self.search_box(ui, (ui.available_width() - 274.0).clamp(76.0, 212.0));
                ui.add_space(20.0);
                if view_icon(ui, ViewIcon::Filter, self.prefs.track_filter).on_hover_text("Show/hide Track Filter").clicked() {
                    self.prefs.track_filter = !self.prefs.track_filter;
                    self.save_prefs();
                }
                ui.add_space(20.0);
                if view_icon(ui, ViewIcon::Category, self.prefs.category_filter)
                    .on_hover_text("Category Filter:\nSearch tracks by category (Genre/Artist/Album).")
                    .clicked()
                {
                    self.prefs.category_filter = !self.prefs.category_filter;
                    self.save_prefs();
                }
                ui.add_space(40.0);
                if view_icon(ui, ViewIcon::ArtList, self.prefs.artwork_view).on_hover_text("Show the entire artwork").clicked() {
                    self.prefs.artwork_view = true;
                    self.save_prefs();
                }
                ui.add_space(20.0);
                if view_icon(ui, ViewIcon::List, !self.prefs.artwork_view).on_hover_text("Track list").clicked() {
                    self.prefs.artwork_view = false;
                    self.save_prefs();
                }
                ui.add_space(20.0);
                if self.view.ranked() {
                    self.ranked_controls(ui);
                } else {
                    self.player_target(ui);
                }
            });
        });
        if self.view.ranked() {
            self.ranked_bar(ui);
        }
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
        if self.view == View::Duplicates && !self.in_sub {
            self.duplicates_bar(ui);
        }
        if self.view == View::Missing && !self.in_sub {
            self.missing_bar(ui, &rows, &mut actions);
        }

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
        let mut cols = if tall { ARTWORK_COLS.to_vec() } else { self.prefs.columns.clone() };
        let numbered = self.view.numbered();
        cols.retain(|c| numbered || *c != Col::Index);
        // A ranked list always shows its ranks, whatever it is sorted by.
        let ranks: Option<HashMap<u32, usize>> = self.view.ranked().then(|| self.view_ids().into_iter().zip(1..).collect());
        if ranks.is_some() && !cols.contains(&Col::Index) {
            cols.insert(0, Col::Index);
        }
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
                .cell_margin(egui::Margin::symmetric(3, 0))
                .id_salt(("tracks", order_key, self.prefs.layout_gen, ranks.is_some()))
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
            table = table.column(Column::exact(24.0));
            for c in &cols {
                table = table.column(match c {
                    Col::Artwork if tall => Column::exact(TALL_ROW_H - 6.0),
                    Col::Preview if tall => Column::exact(194.0),
                    Col::Index if ranks.is_some() => Column::exact(46.0),
                    c if c.fits() && fit.is_some_and(|f| f.is_none_or(|f| f == *c)) => c.column().auto_size_this_frame(true),
                    c => c.column_at(self.prefs.column_widths.iter().find(|w| w.0 == *c).map(|w| (w.1 - 6.0).max(10.0))),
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
                            let name = if *c == Col::Index && ranks.is_some() { "Rank" } else { c.name() };
                            ui.label(RichText::new(name).color(if sorted { theme::ACCENT } else { theme::HEADER_TEXT }).size(14.0));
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
                            resp.context_menu(|ui| column_menu(ui, &cols, Some(*c), numbered, this.sort.0, &mut col_menu));
                        }
                    }
                    let (_, resp) = header.col(header_cell_bg);
                    if !tall {
                        resp.context_menu(|ui| column_menu(ui, &cols, None, numbered, this.sort.0, &mut col_menu));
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
                            // ACTIVE CENSOR's sections: grey, yellow while it is on.
                            if let Some(c) = this.prefs.perf_censor.get(&id) {
                                let r = ui.max_rect();
                                crate::perform::censor::list_mark(ui.painter(), egui::pos2(r.right() - 5.0, r.center().y), c.on);
                                let tip = if c.on { "ACTIVE CENSOR on" } else { "ACTIVE CENSOR set" };
                                ui.interact(r, ui.scope_id().with(("censor", id)), Sense::hover()).on_hover_text(tip);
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
                                Col::Index if ranks.is_some() => {
                                    let rank = ranks.as_ref().and_then(|r| r.get(&id)).copied().unwrap_or(i + 1);
                                    ui.centered_and_justified(|ui| ui.label(RichText::new(rank.to_string()).color(in_perf.map_or(theme::TEXT, |_| LOADED_GREEN))));
                                }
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
                                    let bg = if i % 2 == 0 { 0 } else { 0x19 };
                                    ui.painter().rect_filled(ui.max_rect().expand2(egui::vec2(4.0, 0.0)), 0.0, egui::Color32::from_gray(bg));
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
                                            let r = ui.max_rect().expand2(egui::vec2(2.5, 0.0));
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
                                Col::Key if deck_key.is_some() && camelot_num(&t.key).is_some_and(|k| keys_match(k, deck_key.unwrap(), this.prefs.settings.traffic_range)) => {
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
                                        .on_hover_text(format!("File not found: {}\nRight-click → Auto Relocate or Relocate…", t.path.display()));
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
                        let held = crate::hold_menu::held(&resp);
                        if resp.drag_started() && !held {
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
                        if resp.dragged() && !held {
                            let n = egui::DragAndDrop::payload::<DragTracks>(&resp.ctx).map(|p| p.0.len()).unwrap_or(1);
                            let label = if n == 1 { t.display_title() } else { format!("{n} tracks") };
                            egui::Tooltip::always_open(resp.ctx.clone(), resp.layer_id, resp.id.with("drag"), egui::PopupAnchor::Pointer)
                                .show(|ui| ui.label(label));
                        }
                        let at = resp.interact_pointer_pos();
                        let cell = at.and_then(|p| row_cells.iter().find(|(c, r)| c.editable() && r.x_range().contains(p.x)).copied());
                        let edits = this.prefs.settings.dblclick_edit;
                        if resp.double_clicked() {
                            pending.set(None);
                            if !edits || resp.ctx.input(|i| i.modifiers.alt) {
                                actions.push(RowAction::Load(id));
                            } else if let Some((c, r)) = cell {
                                // Edit Library: the second click opens the cell.
                                actions.push(RowAction::Click { id, cmd: false, shift: false });
                                pending.set(Some((id, c, now, r)));
                            }
                        } else if resp.clicked() {
                            let m = resp.ctx.input(|i| i.modifiers);
                            // One click on a cell of the track already selected (alone) opens it
                            // for editing, as rekordbox does, once a double-click is ruled out.
                            let only = this.selection.len() == 1 && this.selection.contains(&id);
                            if let (true, false, false, Some((c, r))) = (only && !edits, m.command, m.shift, cell) {
                                pending.set(Some((id, c, now, r)));
                            }
                            actions.push(RowAction::Click { id, cmd: m.command, shift: m.shift });
                        } else if (resp.secondary_clicked() || held) && !this.selection.contains(&id) {
                            actions.push(RowAction::Click { id, cmd: false, shift: false });
                        }
                        crate::hold_menu::track_menu(&resp, held, |ui| this.row_menu(ui, id, playlist, &mut actions));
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
        let protected = self.inline_pending.is_some() && self.protected();
        if let Some((id, col, at, _)) = self.inline_pending {
            // A press that began after the click (the second of a double-click) calls it off.
            let pressed = ui.ctx().input(|i| i.pointer.press_start_time()).is_some_and(|t| t > at);
            if pressed || !(self.selection.len() == 1 && self.selection.contains(&id)) {
                self.inline_pending = None;
            } else {
                // The cell opens at once, on the click.
                self.inline_pending = None;
                let text = self.lib.track(id).filter(|_| !protected).map(|t| match col {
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
        if let Some(ie) = self.inline_edit.as_ref().filter(|e| !self.prefs.settings.dblclick_edit && now - e.opened < DOUBLE_CLICK_S) {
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
            // Counted among the shown columns; the hidden "#" keeps its place in the order.
            let target = match rects.get(target) {
                Some((c, _)) => self.prefs.columns.iter().position(|x| x == c),
                None => rects.last().and_then(|(c, _)| self.prefs.columns.iter().position(|x| x == c)).map(|i| i + 1),
            }
            .unwrap_or(target);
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
            let current = if shift {
                self.range_end
                    .filter(|&(anchor, end)| self.anchor == Some(anchor) && self.selection.contains(&anchor) && self.selection.contains(&end))
                    .map(|(_, end)| end)
                    .or(self.anchor)
            } else {
                self.anchor
            };
            let cur = current.and_then(|a| rows.iter().position(|r| *r == a));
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
            for (n, label) in self.load_targets() {
                if ui.button(label).clicked() {
                    actions.push(n.map_or(RowAction::Load(id), |n| RowAction::LoadTo(n, id)));
                    ui.close();
                }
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
        if self.performance() && ui.button("Add tracks to Automix playlist").clicked() {
            actions.push(RowAction::AddToAutomix);
            ui.close();
        }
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
                for b in self.lib.hot_cue_banks.iter().filter(|b| !b.is_folder) {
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
        ui.add_enabled_ui(self.devices.iter().any(|d| self.can_export(d)), |ui| {
            ui.menu_button("Export Track", |ui| {
                theme::rb_menu_style(ui);
                for d in &self.devices {
                    let name = self.device_label(d);
                    if ui.add_enabled(self.can_export(d), egui::Button::new(name)).clicked() {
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
        if self.missing.contains(&id) && ui.button("Auto Relocate").clicked() {
            actions.push(RowAction::AutoRelocate);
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
        if a.edits() && self.protected() {
            return;
        }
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
                        self.range_end = Some((rows[a], id));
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
                self.range_end = None;
            }
            RowAction::Load(id) => self.load_into_deck(id),
            RowAction::LoadTo(n, id) => self.load_to(Some(n), id),
            RowAction::Analyze => self.analyze(sel),
            RowAction::AddTo(pid) => {
                if let Some(p) = self.lib.playlist_mut(pid) {
                    p.track_ids.extend(sel.iter().copied());
                    self.status = format!("Added {} track(s) to {}", sel.len(), p.name);
                }
                self.save();
            }
            RowAction::AddToAutomix => {
                self.automix_add(&sel, None);
                self.status = format!("Added {} track(s) to the Automix playlist", sel.len());
            }
            RowAction::AddToBank(Some(b)) => self.add_hot_cues_to_bank(b, &sel),
            RowAction::AddToBank(None) => {
                self.new_bank(0, &sel);
            }
            RowAction::NewPlaylistWithSelection => {
                let parent = match self.view {
                    View::Playlist(p) => self.lib.playlists.iter().find(|x| x.id == p).map(|x| x.parent).unwrap_or(0),
                    _ => 0,
                };
                let id = self.lib.new_node("New Playlist", parent, false);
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
                    self.relocate_to(id, &f, &sel);
                }
            }
            RowAction::AutoRelocate => self.relocate(&sel),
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
            album_artist: pick(|t| t.album_artist.to_string()),
            original_artist: pick(|t| t.original_artist.to_string()),
            lyricist: pick(|t| t.lyricist.to_string()),
            release_date: pick(|t| t.release_date.to_string()),
            dj_play_count: pick(|t| t.dj_play_count.to_string()),
            hot_cue_auto_load: first.hot_cue_auto_load,
            track_number: pick(|t| t.track_number.to_string()),
            disc_number: pick(|t| t.disc_number.to_string()),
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
        if self.protected() {
            return;
        }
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
        let mut v = ie.text;
        // Fields the editor changes only when named.
        let named = match ie.col {
            Col::AlbumArtist => Some("album_artist"),
            Col::OriginalArtist => Some("original_artist"),
            Col::Lyricist => Some("lyricist"),
            Col::ReleaseDate => Some("release_date"),
            Col::DjPlayCount => Some("dj_play_count"),
            Col::TrackNumber => Some("track_number"),
            Col::DiscNumber => Some("disc_number"),
            _ => None,
        };
        if matches!(ie.col, Col::DjPlayCount | Col::TrackNumber | Col::DiscNumber) && v.trim().is_empty() {
            v = "0".into();
        }
        ed.touched.extend(named);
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
            Col::AlbumArtist => &mut ed.album_artist,
            Col::OriginalArtist => &mut ed.original_artist,
            Col::Lyricist => &mut ed.lyricist,
            Col::ReleaseDate => &mut ed.release_date,
            Col::DjPlayCount => &mut ed.dj_play_count,
            Col::TrackNumber => &mut ed.track_number,
            Col::DiscNumber => &mut ed.disc_number,
            Col::Composer => &mut ed.composer,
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
        let protected = self.prefs.settings.library_protection;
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
                    if protected {
                        ui.disable();
                    }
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
                    if ui.add_enabled(!protected, egui::Button::new("OK").fill(theme::ACCENT_DARK)).clicked() {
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
        if self.protected() {
            return;
        }
        let multi = ed.ids.len() > 1;
        let set = |name: &str| (!multi && ed.touched.is_empty()) || ed.touched.contains(&name);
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
                if ed.touched.contains(&"album_artist") {
                    t.album_artist = ed.album_artist.trim().to_owned();
                }
                if ed.touched.contains(&"original_artist") {
                    t.original_artist = ed.original_artist.trim().to_owned();
                }
                if ed.touched.contains(&"lyricist") {
                    t.lyricist = ed.lyricist.trim().to_owned();
                }
                if ed.touched.contains(&"release_date") {
                    t.release_date = ed.release_date.trim().to_owned();
                }
                if ed.touched.contains(&"dj_play_count") {
                    t.dj_play_count = ed.dj_play_count.trim().parse().unwrap_or(t.dj_play_count);
                }
                if ed.touched.contains(&"hot_cue_auto_load") {
                    t.hot_cue_auto_load = ed.hot_cue_auto_load;
                }
                if ed.touched.contains(&"track_number") {
                    t.track_number = ed.track_number.trim().parse().unwrap_or(t.track_number);
                }
                if ed.touched.contains(&"disc_number") {
                    t.disc_number = ed.disc_number.trim().parse().unwrap_or(t.disc_number);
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

        let changes = toggle.is_some() || add_in.is_some() || delete.is_some() || start_rename.is_some() || commit_rename;
        if changes && self.protected() {
            (toggle, add_in, delete, start_rename) = (None, None, None, None);
            cancel_rename |= commit_rename;
        }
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
const MENU_ORDER: [Col; 38] = [
    Col::Index,
    Col::Preview,
    Col::Artwork,
    Col::Title,
    Col::Artist,
    Col::Bpm,
    Col::Size,
    Col::DiscNumber,
    Col::AlbumArtist,
    Col::TrackNumber,
    Col::Comment,
    Col::Rating,
    Col::Composer,
    Col::Lyricist,
    Col::Time,
    Col::FileType,
    Col::Year,
    Col::MixName,
    Col::Remixer,
    Col::Label,
    Col::OriginalArtist,
    Col::Key,
    Col::ReleaseDate,
    Col::SampleRate,
    Col::Bitrate,
    Col::BitDepth,
    Col::FileName,
    Col::Location,
    Col::DateAdded,
    Col::DateCreated,
    Col::HotCue,
    Col::Publish,
    Col::Message,
    Col::Color,
    Col::DjPlayCount,
    Col::MyTag,
    Col::Genre,
    Col::Album,
];

/// rekordbox's header menu: Auto-fit this column / all columns, then every column with a tick
/// on those shown. The title and the column the list is sorted by can't be hidden.
fn column_menu(ui: &mut egui::Ui, cols: &[Col], here: Option<Col>, numbered: bool, sorted: Col, out: &mut Option<ColMenu>) {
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
    // All of them fit a tall window only.
    let room = (ui.ctx().content_rect().height() - 90.0).max(120.0);
    egui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
        for c in MENU_ORDER {
            if c == Col::Index && !numbered {
                continue;
            }
            if theme::menu_tick(ui, cols.contains(&c), c != Col::Title && c != sorted, c.menu_name()) {
                *out = Some(ColMenu::Toggle(c));
                ui.close();
            }
        }
    });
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
    fn the_traffic_light_reaches_as_far_as_set() {
        let lit = |range| {
            let mut v: Vec<String> = (1..=12).flat_map(|n| [(n, 'A'), (n, 'B')]).filter(|k| keys_match(*k, (12, 'A'), range)).map(|k| format!("{}{}", k.0, k.1)).collect();
            v.sort();
            v.join(" ")
        };
        assert_eq!([1, 2, 3, 4].map(lit), ["12A", "12A 12B", "11A 12A 12B 1A", "11A 11B 12A 12B 1A 1B"]);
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

#[test]
fn export_reference_geometry() {
    assert_eq!(ROW_H, 20.0);
    assert_eq!(TALL_ROW_H, 2.0 * ROW_H);
    assert_eq!(Col::Info.name(), "Summary");
}

#[test]
fn export_painted_row_pitch() {
    let mut app = App::test_app();
    app.prefs.mode = crate::perform::Mode::Export;
    app.prefs.columns = vec![Col::Title];
    for id in 1..=3 {
        app.lib.tracks.push(Track { id, title: format!("pitch{id}"), analyzed: true, ..Default::default() });
    }
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    for (art, pitch) in [(false, 20.0), (true, 40.0)] {
        app.prefs.artwork_view = art;
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1500.0, 500.0))), ..Default::default() }, |ui| app.browser(ui));
        output.textures_delta.clear();
        let ys: Vec<_> = output.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().starts_with("pitch") => Some(t.pos.y),
            _ => None,
        }).collect();
        assert_eq!(ys.len(), 3);
        assert_eq!(ys[1] - ys[0], pitch);
    }
}

#[test]
fn audit_escape_clears_focused_search() {
    let mut app = App::test_app();
    app.search = "needle".into();
    app.focus_search = true;
    let ctx = egui::Context::default();
    let escape = egui::Event::Key {
        key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default(),
    };
    for events in [vec![], vec![escape]] {
        ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| app.search_box(ui, 240.0)).textures_delta.clear();
    }
    assert!(app.search.is_empty());
}

#[test]
fn all_tracks_has_no_number_column() {
    let mut app = App::test_app();
    app.prefs.mode = crate::perform::Mode::Export;
    app.prefs.columns = vec![Col::Index, Col::Title];
    app.lib.tracks.push(Track { id: 1, title: "one".into(), analyzed: true, ..Default::default() });
    let list = app.lib.create_node("list", 0, false);
    app.lib.playlist_mut(list).unwrap().track_ids = vec![1];
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    for (view, shown) in [(View::Collection, false), (View::Playlist(list), true)] {
        app.set_view(view);
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1500.0, 500.0))), ..Default::default() }, |ui| app.browser(ui));
        output.textures_delta.clear();
        let has = |text: &str| output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == text));
        assert!(has("one"));
        assert_eq!(has("#"), shown);
    }
    assert_eq!(app.prefs.columns, vec![Col::Index, Col::Title], "the choice for playlists is kept");
}

#[test]
fn every_column_has_its_rekordbox_id_and_sorts() {
    let app = App::test_app();
    let known: Vec<Col> = (1..80).filter_map(Col::from_rekordbox).collect();
    for c in MENU_ORDER {
        assert_eq!(known.iter().filter(|k| **k == c).count(), 1, "{c:?}");
        assert_eq!(MENU_ORDER.iter().filter(|k| **k == c).count(), 1, "{c:?} twice in the menu");
    }
    assert_eq!(known.len(), MENU_ORDER.len());
    let a = Track { path: "/music/b/one.mp3".into(), file_size: 3 * 1_048_576, sample_rate: 44_100, bit_depth: 16, track_number: 2, dj_play_count: 1, hot_cue_auto_load: true, ..Default::default() };
    let b = Track { path: "/music/a/two.mp3".into(), track_number: 10, dj_play_count: 12, ..Default::default() };
    let texts = |t: &Track| [Col::Size, Col::SampleRate, Col::BitDepth, Col::TrackNumber, Col::DjPlayCount, Col::FileName, Col::Location, Col::HotCue].map(|c| c.text(t, &app));
    assert_eq!(texts(&a), ["3.0 MB", "44100 Hz", "16", "2", "1", "one.mp3", "/music/b/one.mp3", "On"]);
    assert_eq!(texts(&b), ["", "", "", "10", "12", "two.mp3", "/music/a/two.mp3", ""]);
    assert_eq!(Col::TrackNumber.compare(&a, &b), Ordering::Less, "by number, not by text");
    assert_eq!((Col::FileName.compare(&a, &b), Col::Location.compare(&a, &b)), (Ordering::Less, Ordering::Greater));
}

#[test]
fn the_added_columns_are_edited_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::test_app();
    app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
    let id = app.lib.add_track(Track { title: "One".into(), track_number: 4, ..Default::default() });
    let mut edit = |col: Col, text: &str| {
        assert!(col.editable());
        app.finish_inline_edit(InlineEdit { id, col, text: text.into(), focused: true, opened: 0.0, done: Some(true) }, true);
        let t = app.lib.track(id).unwrap();
        assert_eq!(t.title, "One");
        col.text(t, &app)
    };
    for col in [Col::AlbumArtist, Col::Composer, Col::Lyricist, Col::OriginalArtist, Col::ReleaseDate] {
        assert_eq!(edit(col, "2020-01-02"), "2020-01-02", "{col:?}");
        assert_eq!(edit(col, ""), "", "{col:?}");
    }
    for col in [Col::TrackNumber, Col::DiscNumber, Col::DjPlayCount] {
        assert_eq!(edit(col, "7"), "7", "{col:?}");
        assert_eq!(edit(col, "x"), "7", "{col:?}: not a number");
    }
    assert_eq!((edit(Col::TrackNumber, ""), edit(Col::DjPlayCount, "")), (String::new(), "0".into()));
}

#[test]
fn the_column_menu_fits_a_low_window() {
    for h in [240.0, 640.0, 1200.0] {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, h));
        let mut used = 0.0;
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                let r = egui::Area::new(egui::Id::unique("menu")).show(ui.ctx(), |ui| column_menu(ui, &Col::default_set(), None, true, Col::Index, &mut None));
                used = r.response.rect.height();
            });
            out.textures_delta.clear();
        }
        assert!(used > 100.0 && used <= h, "{used} of {h}");
    }
}

#[test]
fn library_protection_refuses_edits_deletes_and_imports_by_hand() {
    use crate::sidebar::Action;
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::test_app();
    app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
    let ctx = egui::Context::default();
    let id = app.lib.add_track(Track { title: "One".into(), ..Default::default() });
    let list = app.lib.create_playlist("List");
    let song = dir.path().join("new.mp3");
    std::fs::write(&song, b"x").unwrap();
    app.selection.insert(id);
    app.prefs.settings.library_protection = true;

    let edit = |app: &mut App| {
        app.apply_row_action(RowAction::SetRating(id, 4), &[id], None);
        app.apply_row_action(RowAction::AddTo(list), &[id], None);
        app.sidebar_action(&ctx, Action::AddTracks(list, vec![id]));
        app.finish_inline_edit(InlineEdit { id, col: Col::Title, text: "Two".into(), focused: true, opened: 0.0, done: Some(true) }, true);
    };
    edit(&mut app);
    app.apply_row_action(RowAction::RemoveFromCollection, &[id], None);
    app.sidebar_action(&ctx, Action::Delete(list));
    app.sidebar_action(&ctx, Action::NewNode { parent: 0, folder: false });
    assert!(app.confirm.is_none(), "nothing is even asked");
    assert_eq!(app.status, "Unable to edit or delete because Library Protection is enabled.");
    let t = app.lib.track(id).unwrap();
    assert_eq!((t.title.as_str(), t.rating), ("One", 0));
    assert_eq!(app.lib.playlists.len(), 1);
    assert!(app.lib.playlists[0].track_ids.is_empty());
    app.import(vec![song.clone()]);
    assert_eq!(app.status, "Unable to import tracks because Library Protection is enabled.");
    assert_eq!(app.lib.tracks.len(), 1);

    // Looking around and working lists stay.
    app.apply_row_action(RowAction::TagList(true), &[id], None);
    assert_eq!(app.prefs.tag_list, [id]);
    app.sidebar_action(&ctx, Action::Select(View::Playlist(list)));
    assert!(app.view == View::Playlist(list));

    app.prefs.settings.library_protection = false;
    app.selection.insert(id); // another list was shown since
    edit(&mut app);
    let t = app.lib.track(id).unwrap();
    assert_eq!((t.title.as_str(), t.rating), ("Two", 4));
    assert_eq!(app.lib.playlists[0].track_ids, [id, id]);
}

#[test]
fn edit_library_chooses_the_click_that_edits_a_cell() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    // (double-click to edit, protected, clicks, Alt) → (a cell opens, the track loads, the status)
    let clicks = |dbl: bool, protected: bool, n: usize, alt: bool| {
        let mut app = App::test_app();
        app.prefs.mode = crate::perform::Mode::Export;
        app.prefs.columns = vec![Col::Title];
        app.prefs.settings.dblclick_edit = dbl;
        app.prefs.settings.library_protection = protected;
        app.lib.tracks.push(Track { id: 1, title: "pitch".into(), analyzed: true, ..Default::default() });
        app.selection.insert(1);
        app.status.clear();
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let modifiers = egui::Modifiers { alt, ..Default::default() };
        let mut time = 1.0;
        let mut frame = |app: &mut App, mut events: Vec<egui::Event>| {
            time += 0.02;
            events.insert(0, egui::Event::ModifiersChanged(modifiers));
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1500.0, 500.0));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() }, |ui| app.browser(ui));
            out.textures_delta.clear();
            out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "pitch" => Some(t.pos + egui::vec2(8.0, 6.0)),
                _ => None,
            })
        };
        frame(&mut app, vec![]);
        let pos = frame(&mut app, vec![]).expect("the row");
        for _ in 0..n {
            for pressed in [true, false] {
                frame(&mut app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers }]);
            }
        }
        frame(&mut app, vec![]);
        (app.inline_edit.is_some(), app.deck.track_id == Some(1), app.status.clone())
    };
    let seen = |(edits, loads, _): (bool, bool, String)| (edits, loads);
    assert_eq!(seen(clicks(true, false, 1, false)), (false, false), "one click only selects");
    assert_eq!(seen(clicks(true, false, 2, false)), (true, false), "a double-click edits");
    assert_eq!(seen(clicks(true, false, 2, true)), (false, true), "with Alt it loads");
    assert_eq!(seen(clicks(false, false, 1, false)), (true, false), "off: one click edits");
    assert_eq!(seen(clicks(false, false, 2, false)), (false, true), "off: a double-click loads");
    for dbl in [false, true] {
        let (edits, loads, status) = clicks(dbl, true, 1 + usize::from(dbl), false);
        assert!(!edits && !loads && status.contains("Library Protection"), "protected: {status}");
    }
    assert_eq!(seen(clicks(false, true, 2, false)), (false, true), "protected tracks still load");
}

#[test]
fn a_track_held_in_the_list_is_selected_and_shows_its_menu() {
    let mut app = App::test_app();
    app.prefs.mode = crate::perform::Mode::Export;
    app.prefs.columns = vec![Col::Title];
    for (id, title) in [(1, "one"), (2, "two")] {
        app.lib.tracks.push(Track { id, title: title.into(), analyzed: true, ..Default::default() });
    }
    app.selection.insert(1);
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    app.sync_hold_menu(&ctx);
    // The frame's texts and where they are.
    let frame = |app: &mut App, time: f64, events| {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1500.0, 900.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() }, |ui| app.browser(ui));
        out.textures_delta.clear();
        out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.pos + egui::vec2(8.0, 6.0))),
            _ => None,
        }).collect::<Vec<_>>()
    };
    frame(&mut app, 0.5, vec![]);
    let pos = frame(&mut app, 0.6, vec![]).iter().find(|t| t.0 == "two").expect("the row").1;
    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    frame(&mut app, 0.8, vec![egui::Event::PointerMoved(pos)]);
    frame(&mut app, 1.0, vec![button(true)]);
    for k in 1..=60 {
        frame(&mut app, 1.0 + f64::from(k) * 0.02, vec![]);
    }
    frame(&mut app, 2.3, vec![button(false)]);
    let texts = frame(&mut app, 2.4, vec![]);
    assert!(texts.iter().any(|t| t.0.contains("Show Information")), "{texts:?}");
    assert_eq!(app.selection.iter().copied().collect::<Vec<_>>(), [2]);
    assert!(!egui::DragAndDrop::has_any_payload(&ctx) && app.inline_edit.is_none());
}
