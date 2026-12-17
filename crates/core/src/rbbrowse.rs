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
}
