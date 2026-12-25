//! rekordbox's browser layout, from its `browseSetting.xml` (in rekordbox's settings folder:
//! `~/Library/Application Support/Pioneer/rekordbox6` on macOS, `%APPDATA%\Pioneer\rekordbox6`
//! on Windows): which columns the track list shows, in what order and how wide, what it is
//! sorted by, and how wide the tree is.
//!
//! Each list keeps a `<VALUE name="TableHeader-…">` with a `TABLELAYOUT` (`sortedCol`,
//! `sortForwards`) of `COLUMN`s (`id`, `visible`, `width`); the panes are `BROWSE` elements
//! (`comp="TreeView"`, `w`). The column ids' meanings follow rbxport (`src/lib/rekordboxBrowse.ts`),
//! Copyright (C) the rbxport authors, GPL-2.0-or-later. The file is only read.

use quick_xml::events::Event;
use std::path::PathBuf;

/// rekordbox's column ids (`COLUMN id`) for the fields rekordcraft shows.
pub mod id {
    pub const DATE_ADDED: u32 = 1;
    /// The `#` column.
    pub const NUMBER: u32 = 20;
    pub const TITLE: u32 = 21;
    pub const ARTIST: u32 = 22;
    pub const ALBUM: u32 = 23;
    pub const GENRE: u32 = 24;
    pub const COMMENT: u32 = 25;
    pub const YEAR: u32 = 26;
    pub const RATING: u32 = 27;
    pub const BPM: u32 = 29;
    pub const REMIXER: u32 = 31;
    pub const LABEL: u32 = 33;
    pub const KEY: u32 = 34;
    pub const COLOR: u32 = 35;
    pub const FILE_TYPE: u32 = 36;
    pub const BITRATE: u32 = 37;
    pub const TIME: u32 = 44;
    pub const ARTWORK: u32 = 60;
    pub const PREVIEW: u32 = 68;
    pub const MY_TAG: u32 = 70;
    pub const DJ_PLAY_COUNT: u32 = 28;
    pub const TRACK_NUMBER: u32 = 30;
    pub const COMPOSER: u32 = 32;
    pub const LOCATION: u32 = 38;
    pub const DATE_CREATED: u32 = 39;
    pub const FILE_NAME: u32 = 41;
    pub const SIZE: u32 = 42;
    pub const SAMPLE_RATE: u32 = 43;
    pub const ALBUM_ARTIST: u32 = 46;
    pub const DISC_NUMBER: u32 = 47;
    pub const MIX_NAME: u32 = 48;
    pub const ORIGINAL_ARTIST: u32 = 49;
    pub const BIT_DEPTH: u32 = 52;
    pub const RELEASE_DATE: u32 = 53;
    pub const HOT_CUE: u32 = 65;
    pub const PUBLISH: u32 = 66;
    pub const MESSAGE: u32 = 67;
    pub const LYRICIST: u32 = 72;
}

/// One column of a list's header.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub id: u32,
    pub visible: bool,
    pub width: f32,
}

/// The collection list's layout and the tree's width.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layout {
    /// The collection's columns in rekordbox's order.
    pub columns: Vec<Column>,
    /// The column the list is sorted by and whether ascending.
    pub sort: Option<(u32, bool)>,
    pub tree_width: Option<f32>,
}

/// rekordbox's settings folder, if rekordbox is installed.
pub fn settings_dir() -> Option<PathBuf> {
    let base = if cfg!(target_os = "macos") { dirs::home_dir()?.join("Library/Application Support") } else { dirs::config_dir()? };
    let dir = base.join("Pioneer/rekordbox6");
    dir.is_dir().then_some(dir)
}

/// rekordbox's Auto Cue Level choices, in its Preferences' order (`AutoCueLeveldB` is the
/// index): eight levels in dB, then MEMORY.
pub const AUTO_CUE_LEVELS: [i8; 8] = [-36, -42, -48, -54, -60, -66, -72, -78];
/// `AutoCueLeveldB` for MEMORY.
pub const AUTO_CUE_MEMORY: u8 = 8;

/// rekordbox's Auto Cue settings (Preferences › Controller › Deck), from its
/// `rekordbox3.settings`: on or off for decks 1–4, and the level's index.
pub fn auto_cue() -> Option<([bool; 4], u8)> {
    parse_auto_cue(&std::fs::read_to_string(settings_dir()?.join("rekordbox3.settings")).ok()?)
}

/// The Auto Cue settings in a `rekordbox3.settings` (`<VALUE name="…" val="…"/>` entries).
pub fn parse_auto_cue(text: &str) -> Option<([bool; 4], u8)> {
    let value = |name: &str| -> Option<String> {
        let key = format!("name=\"{name}\"");
        let at = text.find(&key)? + key.len();
        let rest = &text[at..];
        let v = rest.find("val=\"")? + 5;
        let end = rest[v..].find('"')?;
        Some(rest[v..v + end].to_owned())
    };
    let mut on = [true; 4];
    let mut found = false;
    for (i, o) in on.iter_mut().enumerate() {
        if let Some(v) = value(&format!("AutoCueEnableDeck{}", i + 1)) {
            *o = v != "0";
            found = true;
        }
    }
    let level = value("AutoCueLeveldB").and_then(|v| v.parse::<u8>().ok()).filter(|l| *l <= AUTO_CUE_MEMORY).unwrap_or(4);
    found.then_some((on, level))
}

/// This computer's rekordbox layout, if there is one.
pub fn read() -> Option<Layout> {
    let file = settings_dir()?.join("browseSetting.xml");
    // A normal file is well under a megabyte; anything else is not rekordbox's.
    if std::fs::metadata(&file).ok()?.len() > 4 * 1024 * 1024 {
        return None;
    }
    parse(&std::fs::read_to_string(file).ok()?)
}

/// The layout in a `browseSetting.xml`; `None` when it has no collection header.
pub fn parse(xml: &str) -> Option<Layout> {
    let mut r = quick_xml::Reader::from_str(xml);
    let mut out = Layout::default();
    // Inside `<VALUE name="TableHeader-CollectionTracks">`.
    let mut in_collection = false;
    let mut found = false;
    loop {
        let ev = r.read_event().ok()?;
        match &ev {
            Event::Start(e) | Event::Empty(e) => {
                let attrs: Vec<(String, String)> = e.attributes().flatten().map(|a| (a.key.0.to_string(), a.value.to_string())).collect();
                let attr = |name: &str| attrs.iter().find(|a| a.0 == name).map(|a| a.1.clone());
                match e.name().0 {
                    "VALUE" if matches!(ev, Event::Start(_)) => in_collection = attr("name").as_deref() == Some("TableHeader-CollectionTracks"),
                    "TABLELAYOUT" if in_collection => {
                        found = true;
                        let col = attr("sortedCol").and_then(|v| v.parse::<u32>().ok());
                        let fwd = attr("sortForwards").as_deref() != Some("0");
                        out.sort = col.map(|c| (c, fwd));
                    }
                    "COLUMN" if in_collection => {
                        let (Some(id), Some(width)) = (attr("id").and_then(|v| v.parse().ok()), attr("width").and_then(|v| v.parse::<f32>().ok())) else { continue };
                        out.columns.push(Column { id, visible: attr("visible").as_deref() == Some("1"), width });
                    }
                    "BROWSE" if attr("comp").as_deref() == Some("TreeView") => {
                        out.tree_width = attr("w").and_then(|v| v.parse::<f32>().ok()).filter(|w| (100.0..=4000.0).contains(w));
                    }
                    _ => {}
                }
            }
            Event::End(e) if e.name().0 == "VALUE" => in_collection = false,
            Event::Eof => break,
            _ => {}
        }
    }
    found.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_collection_header_and_tree_width() {
        let xml = r#"<?xml version="1.0"?><SETTINGS>
            <VALUE name="BrowseLayout"><BROWSELAYOUT><BROWSE comp="TreeView" open="1" x="0" y="0" w="307" h="0"/>
              <BROWSE comp="ListView" open="1" x="0" y="0" w="1465" h="479"/></BROWSELAYOUT></VALUE>
            <VALUE name="TableHeader-PlaylistTracks"><TABLELAYOUT sortedCol="20" sortForwards="1" hybridCol="0">
              <COLUMN id="22" visible="1" width="99"/></TABLELAYOUT></VALUE>
            <VALUE name="TableHeader-CollectionTracks"><TABLELAYOUT sortedCol="1" sortForwards="0" hybridCol="0">
              <COLUMN id="20" visible="1" width="30"/><COLUMN id="68" visible="1" width="175"/>
              <COLUMN id="42" visible="0" width="80"/><COLUMN id="21" visible="1" width="304"/></TABLELAYOUT></VALUE>
            </SETTINGS>"#;
        let l = parse(xml).unwrap();
        assert_eq!(l.sort, Some((id::DATE_ADDED, false)));
        assert_eq!(l.tree_width, Some(307.0));
        let cols: Vec<(u32, bool, f32)> = l.columns.iter().map(|c| (c.id, c.visible, c.width)).collect();
        assert_eq!(cols, [(20, true, 30.0), (68, true, 175.0), (42, false, 80.0), (21, true, 304.0)], "the collection's header only");
        assert!(parse("<SETTINGS/>").is_none());
    }

    #[test]
    fn reads_auto_cue_from_rekordbox_settings() {
        let text = r#"<VALUE name="AutoCueLeveldB" val="5"/><VALUE name="AutoCueEnableDeck1" val="0"/>
            <VALUE name="AutoCueEnableDeck2" val="1"/><VALUE name="AutoCueEnableDeck3" val="0"/><VALUE name="AutoCueEnableDeck4" val="0"/>"#;
        assert_eq!(parse_auto_cue(text), Some(([false, true, false, false], 5)));
        assert_eq!(parse_auto_cue("<VALUE name=\"Other\" val=\"1\"/>"), None);
    }

    #[test]
    fn finds_where_the_sound_starts() {
        let mut a = crate::analysis::Analysis { three_band: vec![0; 3 * 600], ..Default::default() };
        a.three_band[3 * 150 + 1] = 2; // a whisper at 1 s
        a.three_band[3 * 300] = 100; // loud at 2 s
        assert_eq!(crate::analysis::first_sound_s(&a, -78.0), Some(1.0));
        assert_eq!(crate::analysis::first_sound_s(&a, -36.0), Some(2.0));
        assert_eq!(crate::analysis::first_sound_s(&crate::analysis::Analysis::default(), -60.0), None);
    }
}
