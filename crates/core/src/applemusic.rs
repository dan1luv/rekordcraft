//! Apple Music (Music.app) library: its tracks and playlists, read through Apple's
//! iTunesLibrary framework (macOS only). Edits go through Music's AppleScript ([`edit`]).
//! An iTunes library XML ([`xml`]) gives the same, to be read only.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::library::{Library, Track};

pub mod edit;
pub mod xml;
#[cfg(target_os = "macos")]
mod itl;
#[cfg(target_os = "macos")]
pub use itl::read;

/// Music.app exists only on macOS.
#[cfg(not(target_os = "macos"))]
pub fn read() -> anyhow::Result<AmLibrary> {
    anyhow::bail!("Apple Music is read on macOS only")
}

/// A Music track with a local file.
#[derive(Clone, Debug, Default)]
pub struct AmTrack {
    /// Music's persistent ID: 16 upper-case hex digits, as AppleScript shows it.
    pub pid: String,
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub grouping: String,
    pub bpm: f32,
    pub duration_s: f32,
    /// The file is there now (its drive may be unplugged, or the file moved).
    pub available: bool,
    /// What an iTunes library XML says about it; its own id, path and so on are not set.
    pub info: Option<Box<Track>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AmKind {
    Playlist,
    Smart,
    Folder,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AmPlaylist {
    pub pid: String,
    pub parent: Option<String>,
    pub name: String,
    pub kind: AmKind,
    /// Track pids in Music's order.
    pub tracks: Vec<String>,
    /// Entries left out of `tracks` (no local file): positions here no longer match Music's.
    pub hidden: usize,
}

impl AmPlaylist {
    /// A plain playlist the user made, every entry shown: tracks can be added, removed and
    /// reordered by their position.
    pub fn editable(&self) -> bool {
        self.kind == AmKind::Playlist && self.hidden == 0 && !xml::is_xml(&self.pid)
    }

    /// Take Music's list (after an edit): unknown entries are left out and counted.
    pub fn set_tracks(&mut self, music: Vec<String>, known: &HashMap<String, AmTrack>) {
        let n = music.len();
        self.tracks = music.into_iter().filter(|t| known.contains_key(t)).collect();
        self.hidden = n - self.tracks.len();
    }
}

#[derive(Clone, Debug, Default)]
pub struct AmLibrary {
    pub tracks: HashMap<String, AmTrack>,
    /// In Music's order, without the master list and Music's own lists.
    pub playlists: Vec<AmPlaylist>,
    /// "All Tracks": the master list's order.
    pub all: Vec<String>,
    /// Items with no local file (streaming, cloud-only, DRM).
    pub skipped: usize,
}

impl AmLibrary {
    pub fn playlist(&self, pid: &str) -> Option<&AmPlaylist> {
        self.playlists.iter().find(|p| p.pid == pid)
    }

    pub fn playlist_mut(&mut self, pid: &str) -> Option<&mut AmPlaylist> {
        self.playlists.iter_mut().find(|p| p.pid == pid)
    }

    /// Track pids of a node: All Tracks for `None`, a playlist's tracks, or for a folder
    /// every track of the playlists under it (first appearance kept).
    pub fn node_tracks(&self, pid: Option<&str>) -> Vec<String> {
        let Some(pid) = pid else { return self.all.clone() };
        let Some(p) = self.playlist(pid) else { return Vec::new() };
        if p.kind != AmKind::Folder {
            return p.tracks.clone();
        }
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for child in self.playlists.iter().filter(|c| c.parent.as_deref() == Some(pid)) {
            for t in self.node_tracks(Some(&child.pid)) {
                if seen.insert(t.clone()) {
                    out.push(t);
                }
            }
        }
        out
    }
}

/// Name of the collection folder Music playlists are imported into.
pub const APPLE_MUSIC_FOLDER: &str = "Apple Music";
/// And those of an iTunes library.
pub const ITUNES_FOLDER: &str = "iTunes";

/// The folder the playlist or folder `pid` is imported into.
pub fn import_folder(pid: &str) -> &'static str {
    if xml::is_xml(pid) { ITUNES_FOLDER } else { APPLE_MUSIC_FOLDER }
}

/// What bringing Music tracks or playlists into the collection did.
#[derive(Debug, Default, PartialEq)]
pub struct AmImport {
    /// Collection ids of the tracks, in Music's order.
    pub ids: Vec<u32>,
    /// Ids of the tracks new to the collection.
    pub added: Vec<u32>,
    /// Tracks left out: unknown, file missing or not audio.
    pub skipped: usize,
    /// The imported playlist or folder (0 when only tracks were added).
    pub node: u32,
}

impl Library {
    /// Collection ids for Music tracks; files not in the collection yet are added, with Music's
    /// Grouping as their label when `grouping` is on.
    pub fn add_apple_music_tracks(&mut self, am: &AmLibrary, pids: &[String], grouping: bool) -> AmImport {
        let mut r = AmImport::default();
        for pid in pids {
            let id = am.tracks.get(pid).filter(|t| t.available).and_then(|t| self.am_track_id(t, grouping, &mut r.added));
            match id {
                Some(id) => r.ids.push(id),
                None => r.skipped += 1,
            }
        }
        r
    }

    /// Mirror a playlist or folder under the "Apple Music" or "iTunes" collection folder, adding
    /// its tracks first. A node with the same name in the same place is reused and its list
    /// replaced, so importing again updates instead of copying.
    pub fn import_apple_music(&mut self, am: &AmLibrary, pid: &str, grouping: bool) -> AmImport {
        let root = self.child_node(0, import_folder(pid), true);
        let mut r = AmImport::default();
        r.node = self.import_am_node(am, pid, root, (grouping, false), &mut r);
        r
    }

    /// A playlist or folder as a new one in the folder `parent` (0: at the top).
    pub fn import_apple_music_to(&mut self, am: &AmLibrary, pid: &str, parent: u32, grouping: bool) -> AmImport {
        let mut r = AmImport::default();
        r.node = self.import_am_node(am, pid, parent, (grouping, true), &mut r);
        r
    }

    /// Take the information of an iTunes library into tracks of the collection again; returns
    /// how many it knows.
    pub fn itunes_info(&mut self, am: &AmLibrary, ids: &[u32], grouping: bool) -> usize {
        // Only files of the same name are looked up on the disk.
        let names: HashSet<_> = ids.iter().filter_map(|id| self.track(*id)?.path.file_name().map(|n| n.to_os_string())).collect();
        let named = |t: &&AmTrack| t.available && t.path.file_name().is_some_and(|n| names.contains(n));
        let by_path: HashMap<PathBuf, &AmTrack> = am.tracks.values().filter(named).map(|t| (t.path.canonicalize().unwrap_or_else(|_| t.path.clone()), t)).collect();
        let mut n = 0;
        for id in ids {
            if let Some(t) = self.track_mut(*id) {
                if let Some(from) = by_path.get(&t.path) {
                    from.give_info(t, grouping);
                    n += 1;
                }
            }
        }
        n
    }

    /// `new`: never into a playlist or folder that is there already.
    fn import_am_node(&mut self, am: &AmLibrary, pid: &str, parent: u32, (grouping, new): (bool, bool), r: &mut AmImport) -> u32 {
        let Some(p) = am.playlist(pid) else { return 0 };
        if p.kind == AmKind::Folder {
            let folder = if new { self.create_node(&p.name, parent, true) } else { self.child_node(parent, &p.name, true) };
            let children: Vec<String> = am.playlists.iter().filter(|c| c.parent.as_deref() == Some(pid)).map(|c| c.pid.clone()).collect();
            for c in children {
                self.import_am_node(am, &c, folder, (grouping, new), r);
            }
            return folder;
        }
        let tracks = self.add_apple_music_tracks(am, &p.tracks, grouping);
        let id = if new { self.create_node(&p.name, parent, false) } else { self.child_node(parent, &p.name, false) };
        if let Some(pl) = self.playlist_mut(id) {
            pl.track_ids = tracks.ids.clone();
        }
        r.ids.extend(tracks.ids);
        r.added.extend(tracks.added);
        r.skipped += tracks.skipped;
        id
    }

    /// The playlist or folder called `name` under `parent`, created when missing.
    fn child_node(&mut self, parent: u32, name: &str, is_folder: bool) -> u32 {
        let found = self.playlists.iter().find(|p| p.parent == parent && p.is_folder == is_folder && p.smart.is_none() && p.name == name);
        match found {
            Some(p) => p.id,
            None => self.create_node(name, parent, is_folder),
        }
    }

    fn am_track_id(&mut self, t: &AmTrack, grouping: bool, added: &mut Vec<u32>) -> Option<u32> {
        let path = t.path.canonicalize().unwrap_or_else(|_| t.path.clone());
        if let Some(id) = self.track_by_path(&path) {
            return Some(id);
        }
        let new = self.import_paths(&[path]);
        added.extend(&new);
        let id = new.first().copied()?;
        // A track without a grouping keeps the label of its file's tags.
        let label = t.grouping.trim();
        if let Some(track) = self.track_mut(id).filter(|_| grouping && !label.is_empty()) {
            track.label = label.to_string();
        }
        if let Some(track) = self.track_mut(id) {
            t.give_info(track, grouping);
        }
        Some(id)
    }
}

/// One media item as the framework gives it, before filtering.
#[derive(Clone, Debug, Default)]
pub struct RawItem {
    pub pid: String,
    pub location: Option<PathBuf>,
    pub cloud: bool,
    pub drm: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub grouping: String,
    pub bpm: f32,
    pub duration_s: f32,
}

/// One playlist as the framework gives it, before filtering.
#[derive(Clone, Debug)]
pub struct RawPlaylist {
    pub pid: String,
    pub parent: Option<String>,
    pub name: String,
    pub kind: AmKind,
    /// One of Music's own lists (Music, Movies, TV Shows …).
    pub distinguished: bool,
    /// The "Library" list holding every item.
    pub master: bool,
    pub items: Vec<String>,
}

/// Shape the framework's rows: items without a local file are dropped (and counted), the
/// master list becomes `all`, Music's own lists are hidden, and playlist entries of dropped
/// items go.
pub fn build(items: Vec<RawItem>, playlists: Vec<RawPlaylist>) -> AmLibrary {
    let mut lib = AmLibrary::default();
    for i in items {
        let Some(path) = i.location.filter(|_| !i.cloud && !i.drm) else {
            lib.skipped += 1;
            continue;
        };
        let t = AmTrack {
            available: path.exists(),
            pid: i.pid,
            path,
            title: i.title,
            artist: i.artist,
            album: i.album,
            genre: i.genre,
            grouping: i.grouping,
            bpm: i.bpm,
            duration_s: i.duration_s,
            info: None,
        };
        lib.tracks.insert(t.pid.clone(), t);
    }
    build_lists(&mut lib, playlists);
    lib
}

/// The playlists over the tracks `lib` has.
fn build_lists(lib: &mut AmLibrary, playlists: Vec<RawPlaylist>) {
    for p in playlists {
        let mut pl = AmPlaylist {
            pid: p.pid,
            parent: p.parent,
            name: p.name,
            kind: p.kind,
            tracks: Vec::new(),
            hidden: 0,
        };
        pl.set_tracks(p.items, &lib.tracks);
        if p.master {
            lib.all = pl.tracks;
        } else if !p.distinguished {
            lib.playlists.push(pl);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(pid: &str, path: &str) -> RawItem {
        RawItem {
            pid: pid.into(),
            location: Some(path.into()),
            title: format!("t{pid}"),
            ..Default::default()
        }
    }

    fn list(pid: &str, parent: Option<&str>, kind: AmKind, items: &[&str]) -> RawPlaylist {
        RawPlaylist {
            pid: pid.into(),
            parent: parent.map(Into::into),
            name: format!("p{pid}"),
            kind,
            distinguished: false,
            master: false,
            items: items.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn sample(dir: &std::path::Path) -> AmLibrary {
        let here = dir.join("a.mp3");
        std::fs::write(&here, b"x").unwrap();
        let mut stream = item("C", "");
        stream.location = None;
        let mut cloud = item("D", "/x/d.mp3");
        cloud.cloud = true;
        let mut drm = item("E", "/x/e.m4p");
        drm.drm = true;
        let items = vec![item("A", here.to_str().unwrap()), item("B", "/nowhere/b.mp3"), stream, cloud, drm];
        let mut master = list("M", None, AmKind::Playlist, &["A", "B", "C", "D", "E"]);
        master.master = true;
        let mut music = list("MU", None, AmKind::Playlist, &["A", "B"]);
        music.distinguished = true;
        let lists = vec![
            master,
            music,
            list("F", None, AmKind::Folder, &[]),
            list("P1", Some("F"), AmKind::Playlist, &["B", "C", "A"]),
            list("P2", Some("F"), AmKind::Playlist, &["A", "E"]),
            list("S", None, AmKind::Smart, &["A"]),
        ];
        build(items, lists)
    }

    #[test]
    fn tracks_without_a_local_file_are_dropped_and_counted() {
        let tmp = tempfile::tempdir().unwrap();
        let lib = sample(tmp.path());
        let mut pids: Vec<&String> = lib.tracks.keys().collect();
        pids.sort();
        assert_eq!(pids, ["A", "B"]);
        assert_eq!(lib.skipped, 3);
    }

    #[test]
    fn missing_file_is_listed_but_not_available() {
        let tmp = tempfile::tempdir().unwrap();
        let lib = sample(tmp.path());
        assert!(lib.tracks["A"].available);
        assert!(!lib.tracks["B"].available);
    }

    #[test]
    fn master_becomes_all_tracks_and_musics_own_lists_are_hidden() {
        let tmp = tempfile::tempdir().unwrap();
        let lib = sample(tmp.path());
        assert_eq!(lib.all, ["A", "B"]);
        let names: Vec<&str> = lib.playlists.iter().map(|p| p.pid.as_str()).collect();
        assert_eq!(names, ["F", "P1", "P2", "S"]);
    }

    #[test]
    fn playlists_keep_order_nesting_and_drop_skipped_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let lib = sample(tmp.path());
        let p1 = lib.playlist("P1").unwrap();
        assert_eq!(p1.tracks, ["B", "A"]);
        assert_eq!(p1.hidden, 1);
        assert_eq!(p1.parent.as_deref(), Some("F"));
        assert_eq!(lib.playlist("P2").unwrap().tracks, ["A"]);
    }

    #[test]
    fn only_plain_playlists_are_editable() {
        let tmp = tempfile::tempdir().unwrap();
        let lib = sample(tmp.path());
        assert!(!lib.playlist("P1").unwrap().editable(), "a hidden entry shifts positions");
        assert!(!lib.playlist("P2").unwrap().editable());
        let mut lib = lib;
        let known = lib.tracks.clone();
        lib.playlist_mut("P2").unwrap().set_tracks(vec!["A".into()], &known);
        assert!(lib.playlist("P2").unwrap().editable());
        assert!(!lib.playlist("F").unwrap().editable());
        assert!(!lib.playlist("S").unwrap().editable());
    }

    #[test]
    fn node_tracks_of_all_playlist_and_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let lib = sample(tmp.path());
        assert_eq!(lib.node_tracks(None), ["A", "B"]);
        assert_eq!(lib.node_tracks(Some("P1")), ["B", "A"]);
        assert_eq!(lib.node_tracks(Some("F")), ["B", "A"]);
        assert!(lib.node_tracks(Some("nope")).is_empty());
    }

    fn lib_with_files(dir: &std::path::Path) -> AmLibrary {
        let mut items = Vec::new();
        for n in ["A", "B", "C"] {
            let f = dir.join(format!("{n}.mp3"));
            std::fs::write(&f, b"x").unwrap();
            items.push(item(n, f.to_str().unwrap()));
        }
        items.push(item("G", "/nowhere/g.mp3"));
        let lists = vec![
            list("F", None, AmKind::Folder, &[]),
            list("P1", Some("F"), AmKind::Playlist, &["B", "A", "G"]),
            list("P2", Some("F"), AmKind::Smart, &["C"]),
            list("P3", None, AmKind::Playlist, &["C", "A"]),
        ];
        build(items, lists)
    }

    #[test]
    fn adding_tracks_reuses_collection_files_and_skips_missing_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let am = lib_with_files(tmp.path());
        let mut lib = Library::default();
        let first = lib.add_apple_music_tracks(&am, &["A".into(), "G".into(), "nope".into()], false);
        assert_eq!(first.added.len(), 1);
        assert_eq!(first.ids, first.added);
        assert_eq!(first.skipped, 2);
        let again = lib.add_apple_music_tracks(&am, &["A".into(), "B".into()], false);
        assert_eq!(again.ids[0], first.ids[0]);
        assert_eq!(again.added.len(), 1);
        assert_eq!(lib.tracks.len(), 2);
    }

    #[test]
    fn grouping_becomes_the_label_of_new_tracks_when_asked() {
        let tmp = tempfile::tempdir().unwrap();
        let mut am = lib_with_files(tmp.path());
        am.tracks.get_mut("A").unwrap().grouping = " Warm-up ".into();
        am.tracks.get_mut("B").unwrap().grouping = "Peak".into();
        let mut lib = Library::default();
        let label = |lib: &Library, id: u32| lib.track(id).unwrap().label.clone();
        let a = lib.add_apple_music_tracks(&am, &["A".into()], false).ids[0];
        assert_eq!(label(&lib, a), "", "off");
        let ids = lib.import_apple_music(&am, "P1", true).ids;
        assert_eq!(label(&lib, ids[0]), "Peak");
        assert_eq!((ids[1], label(&lib, a).as_str()), (a, ""), "a track of the collection is left alone");
        let c = lib.add_apple_music_tracks(&am, &["C".into()], true).ids[0];
        assert_eq!(label(&lib, c), "", "no grouping");
    }

    #[test]
    fn import_mirrors_the_folder_under_apple_music() {
        let tmp = tempfile::tempdir().unwrap();
        let am = lib_with_files(tmp.path());
        let mut lib = Library::default();
        let r = lib.import_apple_music(&am, "F", false);
        let root = lib.playlists.iter().find(|p| p.parent == 0 && p.name == APPLE_MUSIC_FOLDER).unwrap().clone();
        assert!(root.is_folder);
        let folder = lib.playlist_mut(r.node).unwrap().clone();
        assert!(folder.is_folder);
        assert_eq!(folder.parent, root.id);
        assert_eq!(folder.name, "pF");
        let kids: Vec<_> = lib.playlists.iter().filter(|p| p.parent == folder.id).collect();
        assert_eq!(kids.len(), 2);
        let p1 = kids.iter().find(|p| p.name == "pP1").unwrap();
        let path = |id: u32| lib.track(id).unwrap().path.file_name().unwrap().to_string_lossy().into_owned();
        let names: Vec<String> = p1.track_ids.iter().map(|id| path(*id)).collect();
        assert_eq!(names, ["B.mp3", "A.mp3"]);
        assert_eq!(r.skipped, 1);
        assert_eq!(r.added.len(), 3);
    }

    #[test]
    fn importing_again_updates_the_same_playlist() {
        let tmp = tempfile::tempdir().unwrap();
        let mut am = lib_with_files(tmp.path());
        let mut lib = Library::default();
        let first = lib.import_apple_music(&am, "P3", false);
        let count = lib.playlists.len();
        am.playlist_mut("P3").unwrap().tracks = vec!["B".into()];
        let second = lib.import_apple_music(&am, "P3", false);
        assert_eq!(second.node, first.node);
        assert_eq!(lib.playlists.len(), count);
        let p = lib.playlist_mut(first.node).unwrap();
        assert_eq!(p.track_ids.len(), 1);
        assert_eq!(lib.tracks.len(), 3);
    }
}
