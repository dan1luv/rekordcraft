//! The local collection: tracks, playlists and cached analysis.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::analysis::Analysis;
use crate::anlz::Cue;

pub const AUDIO_EXTENSIONS: [&str; 9] = ["mp3", "m4a", "mp4", "aac", "flac", "fla", "wav", "aif", "aiff"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Track {
    pub id: u32,
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    #[serde(default)]
    pub lyricist: String,
    #[serde(default)]
    pub release_date: String,
    #[serde(default)]
    pub dj_play_count: u32,
    #[serde(default)]
    pub hot_cue_auto_load: bool,
    #[serde(default)]
    pub mix_name: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub publish_track_info: bool,
    #[serde(default)]
    pub date_created: String,
    pub genre: String,
    pub label: String,
    pub remixer: String,
    pub composer: String,
    pub original_artist: String,
    pub key: String,
    pub comment: String,
    pub isrc: String,
    pub year: u16,
    pub track_number: u32,
    pub disc_number: u16,
    /// BPM from the analysis, or from the tags before analysis.
    pub bpm: f32,
    pub duration_s: f32,
    pub sample_rate: u32,
    pub bit_depth: u16,
    pub bitrate: u32,
    pub file_size: u64,
    pub rating: u8,
    /// 0 = none, 1..8 = Pink … Purple.
    pub color: u8,
    pub date_added: String,
    pub analyzed: bool,
    #[serde(default)]
    pub cues: Vec<Cue>,
    #[serde(default)]
    pub has_artwork: bool,
    /// My Tag ids.
    #[serde(default)]
    pub tags: Vec<u32>,
    /// The beat grid is locked: no grid edits, and re-analysis keeps it.
    #[serde(default)]
    pub grid_locked: bool,
    /// Beat grid brought in from rekordbox, waiting for the track's analysis to exist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub imported_grid: Vec<crate::analysis::GridSection>,
    /// The beat grid came from rekordbox: re-analysis keeps it.
    #[serde(default)]
    pub rekordbox_grid: bool,
    /// The track of rekordbox's own library this one is (its `djmdContent` id), set when the
    /// library is mirrored: edits to it are written back there (see `rbsync`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rekordbox_id: Option<String>,
    /// rekordbox's Track Type: a normal track, or a Oneshot / Loop sample.
    #[serde(default, skip_serializing_if = "TrackType::is_normal")]
    pub track_type: TrackType,
    /// Auto gain in dB set by hand (DUAL PLAYER's A-GAIN) or brought in from rekordbox's
    /// library; `None`: the analysis's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_gain: Option<f32>,
    /// Cut out of a track for the sampler (CAPTURE): listed under Sampler › Capture, and not
    /// with the collection's tracks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub capture: bool,
}

/// rekordbox's Track Type (track list > right click > Track Type). A sample loaded into a
/// sampler slot sets the slot's play mode; the list shows → for Oneshot and ↩ for Loop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackType {
    #[default]
    Normal,
    OneShot,
    Loop,
}

impl TrackType {
    pub fn is_normal(&self) -> bool {
        *self == TrackType::Normal
    }
}

impl Track {
    pub fn file_type_code(&self) -> u16 {
        match extension(&self.path).as_str() {
            "mp3" => 1,
            "m4a" | "mp4" | "aac" => 4,
            "flac" | "fla" => 5,
            "wav" => 11,
            "aif" | "aiff" => 12,
            _ => 0,
        }
    }

    pub fn display_title(&self) -> String {
        if self.title.is_empty() {
            self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            self.title.clone()
        }
    }
}

pub fn extension(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn is_audio(p: &Path) -> bool {
    AUDIO_EXTENSIONS.contains(&extension(p).as_str())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Playlist {
    pub id: u32,
    pub name: String,
    pub track_ids: Vec<u32>,
    /// Parent folder id, 0 = root.
    #[serde(default)]
    pub parent: u32,
    #[serde(default)]
    pub is_folder: bool,
    /// An intelligent playlist: `track_ids` are the tracks matching these rules, recomputed
    /// by [`Library::refresh_smart`] whenever the collection changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smart: Option<crate::smart::Rules>,
    /// The playlist or folder of rekordbox's own library this one mirrors (its `djmdPlaylist`
    /// id): [`Library::sync_rekordbox`] keeps it as rekordbox has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rekordbox_id: Option<String>,
    /// The picture rekordbox has on it, as the two last agreed: its file's MD5 (its path stays
    /// the same when the picture is changed). One chosen here stays until rekordbox's changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rekordbox_artwork: Option<String>,
    /// The picture was chosen or taken off here and rekordbox does not know yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub artwork_edited: bool,
}

/// The playlist whose cues Intelligent Cue learns from, and its id in rekordbox's library.
pub const CUE_PLAYLIST: &str = "CUE Analysis Playlist";
const CUE_PLAYLIST_ID: &str = "200000";

impl Playlist {
    /// Tracks can be added, removed and reordered by hand: a plain playlist.
    pub fn editable(&self) -> bool {
        !self.is_folder && self.smart.is_none()
    }
}

/// One slot of a Hot Cue Bank List: a hot cue (or loop) copied from a track. Players load
/// the slots of a list onto their hot cue pads A–H.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BankEntry {
    /// The pad, 1–8 for A–H. Lists saved before slots could stay empty have none (0): there
    /// the place in the list says it.
    #[serde(default)]
    pub slot: u32,
    pub track_id: u32,
    pub time_ms: u32,
    /// Loop end, if the cue is a loop.
    #[serde(default)]
    pub loop_end_ms: Option<u32>,
    #[serde(default)]
    pub comment: String,
}

/// A Hot Cue Bank List: up to [`BANK_SLOTS`] hot cues from any tracks. Or a folder of them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HotCueBank {
    pub id: u32,
    pub name: String,
    /// In order of their slots, some of which may be empty.
    pub entries: Vec<BankEntry>,
    /// Parent folder id, 0 = root.
    #[serde(default)]
    pub parent: u32,
    #[serde(default)]
    pub is_folder: bool,
}

impl HotCueBank {
    /// What is in a slot (1–8).
    pub fn slot(&self, n: u32) -> Option<&BankEntry> {
        self.entries.iter().find(|e| e.slot == n)
    }

    /// Put a cue into its slot, in place of what is there.
    pub fn put(&mut self, e: BankEntry) {
        self.clear(e.slot);
        self.entries.push(e);
        self.entries.sort_by_key(|e| e.slot);
    }

    pub fn clear(&mut self, n: u32) {
        self.entries.retain(|e| e.slot != n);
    }

    /// Two slots change places; either may be empty.
    pub fn swap(&mut self, a: u32, b: u32) {
        for e in &mut self.entries {
            if e.slot == a {
                e.slot = b;
            } else if e.slot == b {
                e.slot = a;
            }
        }
        self.entries.sort_by_key(|e| e.slot);
    }
}

/// Slots in a Hot Cue Bank List: one per hot cue pad, A–H.
pub const BANK_SLOTS: usize = 8;

/// A history playlist: tracks in the order they were played.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryList {
    pub id: u32,
    pub name: String,
    /// `YYYY-MM-DD`.
    pub date: String,
    pub track_ids: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MyTag {
    pub id: u32,
    pub name: String,
    /// The tag of rekordbox's own library this one is (its `djmdMyTag` id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rekordbox_id: Option<String>,
}

/// A My Tag category ("column"). There are always four; they can be renamed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagCategory {
    pub id: u32,
    pub name: String,
    pub tags: Vec<MyTag>,
    /// The category of rekordbox's own library this one is (its `djmdMyTag` id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rekordbox_id: Option<String>,
}

/// Starting categories and tags, the same set a fresh rekordbox collection has.
pub(crate) fn default_my_tags() -> Vec<TagCategory> {
    let cats: [(&str, &[&str]); 4] = [
        ("Genre", &["Acid House", "Deep House", "Techno", "Nu Disco", "Electro House", "Bass Music", "Trap"]),
        ("Components", &["Synth", "Vocal", "Beat", "Sub Bass", "Percussion", "Piano", "Dark", "Upper"]),
        ("Situation", &["Main Floor", "Second Floor", "Lounge", "Mid Night", "Morning", "Build up", "Peak Time", "Build down"]),
        ("Untitled Column", &["My Comment"]),
    ];
    let mut next = 1;
    cats.iter()
        .enumerate()
        .map(|(i, (name, tags))| TagCategory {
            id: i as u32 + 1,
            name: name.to_string(),
            tags: tags
                .iter()
                .map(|t| {
                    next += 1;
                    MyTag { id: next - 1, name: t.to_string(), rekordbox_id: None }
                })
                .collect(),
            rekordbox_id: None,
        })
        .collect()
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Library {
    pub tracks: Vec<Track>,
    pub playlists: Vec<Playlist>,
    /// Tracks played in the deck, and history imported from devices.
    #[serde(default)]
    pub history: Vec<HistoryList>,
    /// The four My Tag categories with their tags.
    #[serde(default)]
    pub my_tags: Vec<TagCategory>,
    /// Hot Cue Bank Lists.
    #[serde(default)]
    pub hot_cue_banks: Vec<HotCueBank>,
    /// Pairs of tracks marked as a good match (rekordbox's Matching button); either order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) matching: Vec<(u32, u32)>,
    next_track_id: u32,
    next_playlist_id: u32,
    /// Folder managed by the rekordbox XML importer. Older libraries have no marker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) rekordbox_import_folder_id: Option<u32>,
    // Never adopt a user-created folder after the legacy migration.
    #[serde(default)]
    xml_folder_migrated: bool,
    /// rekordbox's library as last mirrored: its files' size and time, so it is read again
    /// only when rekordbox has changed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rekordbox_synced: Option<String>,
    /// The beat grid last taken from rekordbox for each track (a hash), so a sync rewrites a
    /// track's analysis only when rekordbox's grid changed.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub(crate) rekordbox_grids: HashMap<u32, u64>,
    /// What rekordbox's library and this one last agreed on, for the two-way sync: an item
    /// that differs from it here was changed here, one that differs in rekordbox was changed
    /// there (see `rbsync`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rekordbox_base: Option<crate::rbsync::Base>,
    /// rekordbox's ids of the tracks this library added to it (see `rbsync`).
    #[serde(default, skip_serializing_if = "HashSet::is_empty")]
    pub(crate) rekordbox_made: HashSet<String>,
    /// Those of them removed here since: they stay in rekordbox and do not come back.
    #[serde(default, skip_serializing_if = "HashSet::is_empty")]
    pub(crate) rekordbox_left: HashSet<String>,
    /// When each linked track's analysis file was last looked at for a grid edited here.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub(crate) rekordbox_grid_seen: HashMap<u32, u64>,
    #[serde(skip)]
    root: PathBuf,
    /// Tracks loaded straight from a drive, with their analysis from the drive's files: for
    /// this session only, never saved and not in the collection.
    #[serde(skip)]
    drive_tracks: Vec<(Track, Analysis)>,
}

/// Ids from here on are tracks loaded from a drive ([`Library::add_drive_track`]).
pub const DRIVE_TRACK_IDS: u32 = 0x8000_0000;

impl Library {
    /// A track on a drive, to load on a deck without adding it to the collection. Its id
    /// stays the same for the same file during the session.
    pub fn add_drive_track(&mut self, mut t: Track, a: Analysis) -> u32 {
        if let Some((have, _)) = self.drive_tracks.iter().find(|(x, _)| x.path == t.path) {
            return have.id;
        }
        t.id = DRIVE_TRACK_IDS + self.drive_tracks.len() as u32;
        t.analyzed = true;
        let id = t.id;
        self.drive_tracks.push((t, a));
        id
    }

    pub fn is_drive_track(id: u32) -> bool {
        id >= DRIVE_TRACK_IDS
    }

    /// Default location: `~/Library/Application Support/rekordcraft` on macOS.
    /// A library left in the folder of the project's old name (`rekordrs`) is moved here.
    pub fn default_root() -> PathBuf {
        let data = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
        let root = data.join("rekordcraft");
        let old = data.join("rekordrs");
        if !root.exists() && old.is_dir() {
            let _ = std::fs::rename(&old, &root);
        }
        root
    }

    pub fn open(root: &Path) -> Result<Library> {
        std::fs::create_dir_all(root.join("analysis"))?;
        let file = root.join("library.json");
        let mut lib: Library = if file.exists() {
            serde_json::from_slice(&std::fs::read(&file)?).context("library.json is corrupt")?
        } else {
            Library::default()
        };
        if !lib.xml_folder_migrated && lib.rekordbox_import_folder_id.is_none() {
            lib.rekordbox_import_folder_id = lib.playlists.iter()
                .find(|p| p.parent == 0 && p.is_folder && p.name == crate::rbxml::IMPORT_FOLDER)
                .map(|p| p.id);
        }
        lib.xml_folder_migrated = true;
        for b in &mut lib.hot_cue_banks {
            for (i, e) in b.entries.iter_mut().enumerate().filter(|(_, e)| e.slot == 0) {
                e.slot = i as u32 + 1;
            }
        }
        lib.root = root.to_path_buf();
        if lib.my_tags.is_empty() {
            lib.my_tags = default_my_tags();
        }
        Ok(lib)
    }

    /// The folder the collection is stored in.
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn save(&self) -> Result<()> {
        crate::durable::write(&self.root.join("library.json"), &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    pub fn track(&self, id: u32) -> Option<&Track> {
        if Self::is_drive_track(id) {
            return self.drive_tracks.iter().map(|(t, _)| t).find(|t| t.id == id);
        }
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: u32) -> Option<&mut Track> {
        if Self::is_drive_track(id) {
            return self.drive_tracks.iter_mut().map(|(t, _)| t).find(|t| t.id == id);
        }
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    pub fn playlist_mut(&mut self, id: u32) -> Option<&mut Playlist> {
        self.playlists.iter_mut().find(|p| p.id == id)
    }

    pub(crate) fn analysis_path(&self, id: u32) -> PathBuf {
        self.root.join("analysis").join(format!("{id}.json"))
    }

    /// The stored analysis of a track, moved to the current timeline if it is older.
    pub fn load_analysis(&self, id: u32) -> Option<Analysis> {
        if Self::is_drive_track(id) {
            return self.drive_tracks.iter().find(|(t, _)| t.id == id).map(|(_, a)| a.clone());
        }
        let mut a = Self::load_analysis_at(&self.root, id)?;
        if a.timeline < crate::analysis::TIMELINE {
            let lead = self.track(id).map_or(0.0, |t| crate::analysis::timeline_lead_s(&t.path));
            a.move_to_timeline(lead);
            let _ = self.store_analysis(id, &a);
        }
        Some(a)
    }

    pub fn load_analysis_at(root: &Path, id: u32) -> Option<Analysis> {
        let bytes = std::fs::read(root.join("analysis").join(format!("{id}.json"))).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn save_analysis_result(&mut self, id: u32, a: &mut Analysis) -> Result<()> {
        if let Some(t) = self.track(id).filter(|t| !t.imported_grid.is_empty()) {
            a.set_sections(&t.imported_grid);
        }
        self.store_analysis(id, a)?;
        if let Some(t) = self.track_mut(id).filter(|t| !t.imported_grid.is_empty()) {
            t.imported_grid.clear();
            t.rekordbox_grid = true;
        }
        self.apply_analysis(id, a);
        Ok(())
    }

    pub fn store_analysis(&self, id: u32, a: &Analysis) -> Result<()> {
        // A drive's track keeps the drive's analysis; nothing goes to the library.
        if Self::is_drive_track(id) {
            return Ok(());
        }
        // Two exports at once may store the same track's: a reader sees one whole file.
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let path = self.analysis_path(id);
        let tmp = path.with_extension(format!("{}.tmp", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let written = std::fs::write(&tmp, serde_json::to_vec(a)?).and_then(|_| std::fs::rename(&tmp, &path));
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        Ok(written?)
    }

    /// Add files (and folders, recursively). Returns the ids of new tracks; files already in
    /// the collection are skipped.
    pub fn import_paths(&mut self, paths: &[PathBuf]) -> Vec<u32> {
        let mut files = Vec::new();
        for p in paths {
            collect_audio(p, &mut files);
        }
        let mut known: HashSet<PathBuf> = self.tracks.iter().map(|t| t.path.clone()).collect();
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let mut added = Vec::new();
        for f in files {
            let f = f.canonicalize().unwrap_or(f);
            if !known.insert(f.clone()) {
                continue;
            }
            self.next_track_id = self.next_track_id.max(self.tracks.iter().map(|t| t.id).max().unwrap_or(0)) + 1;
            let mut t = read_tags(&f);
            t.id = self.next_track_id;
            t.date_added = today.clone();
            added.push(t.id);
            self.tracks.push(t);
        }
        for id in &added {
            self.refresh_artwork(*id);
        }
        added
    }

    /// The collection's tracks: all but the samples CAPTURE made.
    pub fn collection(&self) -> impl Iterator<Item = &Track> {
        self.tracks.iter().filter(|t| !t.capture)
    }

    /// Add a track built elsewhere (an import); returns its new id.
    pub fn add_track(&mut self, mut t: Track) -> u32 {
        self.next_track_id = self.next_track_id.max(self.tracks.iter().map(|t| t.id).max().unwrap_or(0)) + 1;
        t.id = self.next_track_id;
        self.tracks.push(t);
        self.next_track_id
    }

    /// Put a track's imported beat grid into its stored analysis, if both exist. Returns
    /// whether the analysis changed.
    pub fn apply_imported_grid(&mut self, id: u32) -> bool {
        let Some(grid) = self.track(id).map(|t| t.imported_grid.clone()).filter(|g| !g.is_empty()) else { return false };
        let Some(mut a) = self.load_analysis(id) else { return false };
        a.set_sections(&grid);
        if self.store_analysis(id, &a).is_err() {
            return false;
        }
        if let Some(t) = self.track_mut(id) {
            t.rekordbox_grid = true;
            t.imported_grid.clear();
            t.bpm = a.bpm;
        }
        true
    }

    /// Whether the two tracks are marked as a good match.
    pub fn matched(&self, a: u32, b: u32) -> bool {
        self.matching.iter().any(|p| *p == (a, b) || *p == (b, a))
    }

    /// Mark two tracks of the library as a good match, or take the mark off. Returns whether
    /// anything changed; a track does not match itself, and one on a drive is not kept.
    pub fn set_matched(&mut self, a: u32, b: u32, on: bool) -> bool {
        if on == self.matched(a, b) || on && (a == b || [a, b].iter().any(|id| !self.tracks.iter().any(|t| t.id == *id))) {
            return false;
        }
        if on {
            self.matching.push((a, b));
        } else {
            self.matching.retain(|p| *p != (a, b) && *p != (b, a));
        }
        true
    }

    /// The tracks marked as a good match with `id`.
    pub fn matches_of(&self, id: u32) -> HashSet<u32> {
        self.matching.iter().filter_map(|(a, b)| if *a == id { Some(*b) } else { (*b == id).then_some(*a) }).collect()
    }

    pub fn remove_tracks(&mut self, ids: &HashSet<u32>) {
        self.matching.retain(|(a, b)| !ids.contains(a) && !ids.contains(b));
        for b in &mut self.hot_cue_banks {
            b.entries.retain(|e| !ids.contains(&e.track_id));
        }
        let left = self.tracks.iter().filter(|t| ids.contains(&t.id)).filter_map(|t| t.rekordbox_id.clone());
        let left: Vec<String> = left.filter(|rb| self.rekordbox_made.contains(rb)).collect();
        self.rekordbox_left.extend(left);
        self.tracks.retain(|t| !ids.contains(&t.id));
        for p in &mut self.playlists {
            p.track_ids.retain(|t| !ids.contains(t));
        }
        for id in ids {
            let _ = std::fs::remove_file(self.analysis_path(*id));
            let _ = std::fs::remove_file(self.artwork_path(*id));
        }
    }

    /// The CUE Analysis Playlist: rekordbox's, else one of that name.
    pub fn cue_playlist(&self) -> Option<u32> {
        let plain = || self.playlists.iter().filter(|p| p.editable());
        let own = || plain().find(|p| p.rekordbox_id.is_none() && p.name == CUE_PLAYLIST);
        plain().find(|p| p.rekordbox_id.as_deref() == Some(CUE_PLAYLIST_ID)).or_else(own).map(|p| p.id)
    }

    pub fn create_playlist(&mut self, name: &str) -> u32 {
        self.create_node(name, 0, false)
    }

    /// Create a playlist or folder under `parent` (0 = root).
    pub fn create_node(&mut self, name: &str, parent: u32, is_folder: bool) -> u32 {
        self.next_playlist_id = self.next_playlist_id.max(self.playlists.iter().map(|p| p.id).max().unwrap_or(0)) + 1;
        self.playlists.push(Playlist {
            id: self.next_playlist_id,
            name: name.to_string(),
            track_ids: Vec::new(),
            parent,
            is_folder,
            smart: None,
            rekordbox_id: None,
            rekordbox_artwork: None,
            artwork_edited: false,
        });
        self.next_playlist_id
    }

    /// Create a playlist or folder on top of its siblings, where rekordbox puts one the user makes.
    pub fn new_node(&mut self, name: &str, parent: u32, is_folder: bool) -> u32 {
        let first = self.playlists.iter().position(|p| p.parent == parent);
        let id = self.create_node(name, parent, is_folder);
        if let Some(first) = first {
            self.playlists[first..].rotate_right(1);
        }
        id
    }

    /// Create an intelligent playlist under `parent` (0 = root), on top as well.
    pub fn create_smart(&mut self, name: &str, parent: u32, rules: crate::smart::Rules) -> u32 {
        let id = self.new_node(name, parent, false);
        if let Some(p) = self.playlist_mut(id) {
            p.smart = Some(rules);
        }
        self.refresh_smart();
        id
    }

    // ---- Hot Cue Bank Lists -------------------------------------------------------------------

    pub fn create_bank(&mut self, name: &str) -> u32 {
        self.create_bank_node(name, 0, false)
    }

    /// A new bank list, or a folder for them, under `parent` (0 = root).
    pub fn create_bank_node(&mut self, name: &str, parent: u32, is_folder: bool) -> u32 {
        let id = self.hot_cue_banks.iter().map(|b| b.id).max().unwrap_or(0) + 1;
        self.hot_cue_banks.push(HotCueBank { id, name: name.to_string(), parent, is_folder, entries: Vec::new() });
        id
    }

    /// Delete a bank list, or a folder with everything inside it.
    pub fn delete_bank(&mut self, id: u32) {
        let mut doomed = vec![id];
        let mut i = 0;
        while i < doomed.len() {
            let folder = doomed[i];
            doomed.extend(self.hot_cue_banks.iter().filter(|b| b.parent == folder).map(|b| b.id));
            i += 1;
        }
        self.hot_cue_banks.retain(|b| !doomed.contains(&b.id));
        for id in doomed {
            let _ = std::fs::remove_file(self.bank_artwork_path(id));
        }
    }

    /// Move a bank list or folder into a folder (0 = root), last in it. Not into itself.
    pub fn move_bank(&mut self, id: u32, parent: u32) -> bool {
        if id == parent || self.bank_parents(parent).contains(&id) {
            return false;
        }
        let Some(i) = self.hot_cue_banks.iter().position(|b| b.id == id) else { return false };
        let mut b = self.hot_cue_banks.remove(i);
        b.parent = parent;
        self.hot_cue_banks.push(b);
        true
    }

    /// The ids of the folders above a bank list or folder, innermost first.
    fn bank_parents(&self, id: u32) -> Vec<u32> {
        let up = |id: u32| self.hot_cue_banks.iter().find(|b| b.id == id).map(|b| b.parent).filter(|p| *p != 0);
        std::iter::successors(up(id), |p| up(*p)).take(self.hot_cue_banks.len()).collect()
    }

    /// Names of the folders above a bank list, outermost first.
    pub fn bank_folder_path(&self, id: u32) -> Vec<String> {
        let name = |id: &u32| self.hot_cue_banks.iter().find(|b| b.id == *id).map(|b| b.name.clone());
        self.bank_parents(id).iter().rev().filter_map(name).collect()
    }

    /// The bank lists inside a folder, recursively; `id` itself if it is a list.
    pub fn banks_under(&self, id: u32) -> Vec<u32> {
        let lists = self.hot_cue_banks.iter().filter(|b| !b.is_folder);
        lists.filter(|b| b.id == id || self.bank_parents(b.id).contains(&id)).map(|b| b.id).collect()
    }

    /// A bank list's picture; there is one when the file is there.
    pub fn bank_artwork_path(&self, id: u32) -> PathBuf {
        self.root.join("artwork").join(format!("bank-{id}.jpg"))
    }

    /// Give a bank list a picture (a JPEG or PNG file's bytes), or take it off.
    pub fn set_bank_artwork(&self, id: u32, picture: Option<&[u8]>) -> Result<()> {
        self.store_picture(&self.bank_artwork_path(id), picture)
    }

    pub fn bank_mut(&mut self, id: u32) -> Option<&mut HotCueBank> {
        self.hot_cue_banks.iter_mut().find(|b| b.id == id)
    }

    /// Put hot cues into a bank list, in its first free slots. Returns how many fit.
    pub fn add_to_bank(&mut self, id: u32, entries: Vec<BankEntry>) -> usize {
        let Some(b) = self.bank_mut(id) else { return 0 };
        let free: Vec<u32> = (1..=BANK_SLOTS as u32).filter(|n| b.slot(*n).is_none()).collect();
        let n = entries.len().min(free.len());
        for (slot, e) in free.into_iter().zip(entries) {
            b.put(BankEntry { slot, ..e });
        }
        n
    }

    /// The hot cues (A, B, C…) of a track, as bank entries.
    pub fn hot_cue_entries(&self, track_id: u32) -> Vec<BankEntry> {
        let Some(t) = self.track(track_id) else { return Vec::new() };
        let mut cues: Vec<&Cue> = t.cues.iter().filter(|c| c.hot_cue > 0).collect();
        cues.sort_by_key(|c| c.hot_cue);
        cues.into_iter()
            .map(|c| BankEntry { slot: 0, track_id, time_ms: c.time_ms, loop_end_ms: c.loop_end_ms, comment: c.comment.clone() })
            .collect()
    }

    /// Recompute the tracks of every intelligent playlist from its rules.
    pub fn refresh_smart(&mut self) {
        let fresh: Vec<(usize, Vec<u32>)> =
            self.playlists.iter().enumerate().filter_map(|(i, p)| p.smart.as_ref().map(|r| (i, r.evaluate(self)))).collect();
        for (i, ids) in fresh {
            self.playlists[i].track_ids = ids;
        }
    }

    /// Delete a playlist, or a folder with everything inside it.
    pub fn delete_node(&mut self, id: u32) {
        let mut doomed = vec![id];
        let mut i = 0;
        while i < doomed.len() {
            let cur = doomed[i];
            doomed.extend(self.playlists.iter().filter(|p| p.parent == cur).map(|p| p.id));
            i += 1;
        }
        self.playlists.retain(|p| !doomed.contains(&p.id));
        for id in &doomed {
            let _ = std::fs::remove_file(self.playlist_artwork_path(*id));
        }
        if self.rekordbox_import_folder_id.is_some_and(|id| doomed.contains(&id)) {
            self.rekordbox_import_folder_id = None;
        }
    }

    /// Children of a folder (0 = root), in stored order.
    pub fn children(&self, parent: u32) -> Vec<&Playlist> {
        self.playlists.iter().filter(|p| p.parent == parent).collect()
    }

    /// Sort Items: put the playlists and folders directly under `parent` in order of name.
    pub fn sort_children(&mut self, parent: u32) {
        let slots: Vec<usize> = self.playlists.iter().enumerate().filter(|(_, p)| p.parent == parent).map(|(i, _)| i).collect();
        let mut kids: Vec<Playlist> = slots.iter().map(|i| self.playlists[*i].clone()).collect();
        kids.sort_by_cached_key(|p| p.name.to_lowercase());
        for (slot, p) in slots.into_iter().zip(kids) {
            self.playlists[slot] = p;
        }
    }

    /// All playlists (not folders) inside `id`, recursively; `id` itself if it is a playlist.
    pub fn playlists_under(&self, id: u32) -> Vec<u32> {
        match self.playlists.iter().find(|p| p.id == id) {
            Some(p) if !p.is_folder => vec![id],
            Some(_) => self.children(id).iter().flat_map(|c| self.playlists_under(c.id)).collect(),
            None => Vec::new(),
        }
    }

    /// Names of the folders above `id`, outermost first.
    pub fn folder_path(&self, id: u32) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = self.playlists.iter().find(|p| p.id == id).map(|p| p.parent).unwrap_or(0);
        while cur != 0 {
            let Some(f) = self.playlists.iter().find(|p| p.id == cur) else { break };
            out.push(f.name.clone());
            cur = f.parent;
        }
        out.reverse();
        out
    }

    /// Move a playlist/folder under another folder (0 = root). Refuses to create cycles.
    pub fn move_node(&mut self, id: u32, new_parent: u32) -> bool {
        let mut cur = new_parent;
        while cur != 0 {
            if cur == id {
                return false;
            }
            cur = self.playlists.iter().find(|p| p.id == cur).map(|p| p.parent).unwrap_or(0);
        }
        if let Some(p) = self.playlist_mut(id) {
            p.parent = new_parent;
            return true;
        }
        false
    }

    pub fn artwork_path(&self, id: u32) -> PathBuf {
        self.root.join("artwork").join(format!("{id}.jpg"))
    }

    /// A playlist's picture; there is one when the file is there.
    pub fn playlist_artwork_path(&self, id: u32) -> PathBuf {
        self.root.join("artwork").join(format!("playlist-{id}.jpg"))
    }

    /// Give a playlist a picture (a JPEG or PNG file's bytes), or take it off.
    pub fn set_playlist_artwork(&mut self, id: u32, picture: Option<&[u8]>) -> Result<()> {
        self.store_playlist_artwork(id, picture)?;
        if let Some(p) = self.playlist_mut(id) {
            p.artwork_edited = picture.is_some() || p.rekordbox_artwork.is_some();
        }
        Ok(())
    }

    pub(crate) fn store_playlist_artwork(&self, id: u32, picture: Option<&[u8]>) -> Result<()> {
        self.store_picture(&self.playlist_artwork_path(id), picture)
    }

    fn store_picture(&self, dest: &Path, picture: Option<&[u8]>) -> Result<()> {
        let Some(bytes) = picture else {
            return match std::fs::remove_file(dest) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            };
        };
        let jpeg = crate::artwork::whole_jpeg(bytes, 800)?;
        std::fs::create_dir_all(self.root.join("artwork"))?;
        crate::durable::write(dest, &jpeg)?;
        Ok(())
    }

    /// Extract the embedded cover of a track into the artwork cache (240×240 JPEG).
    pub fn refresh_artwork(&mut self, id: u32) {
        let Some(path) = self.track(id).map(|t| t.path.clone()) else { return };
        let dest = self.artwork_path(id);
        let ok = extract_artwork(&path)
            .and_then(|bytes| crate::artwork::thumbnail_jpeg(&bytes, 240).ok())
            .and_then(|jpg| std::fs::create_dir_all(dest.parent()?).and_then(|_| std::fs::write(&dest, jpg)).ok())
            .is_some();
        if let Some(t) = self.track_mut(id) {
            t.has_artwork = ok;
        }
    }

    // ---- History ---------------------------------------------------------------------------

    /// Append a played track to today's history (not twice in a row).
    pub fn record_play(&mut self, track_id: u32) {
        // History lists collection tracks; a track played straight from a drive is not one.
        if Self::is_drive_track(track_id) {
            return;
        }
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let name = format!("HISTORY {today}");
        if let Some(h) = self.history.iter_mut().find(|h| h.name == name) {
            if h.track_ids.last() != Some(&track_id) {
                h.track_ids.push(track_id);
            }
            return;
        }
        let id = self.history.iter().map(|h| h.id).max().unwrap_or(0) + 1;
        self.history.push(HistoryList { id, name, date: today, track_ids: vec![track_id] });
    }

    /// Add a history list (e.g. imported from a device). Returns its id.
    pub fn add_history(&mut self, name: &str, date: &str, track_ids: Vec<u32>) -> u32 {
        let id = self.history.iter().map(|h| h.id).max().unwrap_or(0) + 1;
        self.history.push(HistoryList { id, name: name.to_string(), date: date.to_string(), track_ids });
        id
    }

    /// Track id for an audio file already in the collection.
    pub fn track_by_path(&self, path: &Path) -> Option<u32> {
        self.tracks.iter().find(|t| t.path == path).map(|t| t.id)
    }

    // ---- My Tag ------------------------------------------------------------------------------

    pub fn tag_name(&self, id: u32) -> Option<&str> {
        self.my_tags.iter().flat_map(|c| &c.tags).find(|t| t.id == id).map(|t| t.name.as_str())
    }

    /// Create a tag in a category. Returns its id.
    pub fn add_tag(&mut self, category: u32, name: &str) -> u32 {
        let id = self.my_tags.iter().flat_map(|c| &c.tags).map(|t| t.id).max().unwrap_or(0) + 1;
        if let Some(c) = self.my_tags.iter_mut().find(|c| c.id == category) {
            c.tags.push(MyTag { id, name: name.to_string(), rekordbox_id: None });
        }
        id
    }

    pub fn rename_tag(&mut self, id: u32, name: &str) {
        if let Some(t) = self.my_tags.iter_mut().flat_map(|c| c.tags.iter_mut()).find(|t| t.id == id) {
            t.name = name.to_string();
        }
    }

    /// Delete a tag and take it off every track.
    pub fn delete_tag(&mut self, id: u32) {
        for c in &mut self.my_tags {
            c.tags.retain(|t| t.id != id);
        }
        for t in &mut self.tracks {
            t.tags.retain(|x| *x != id);
        }
    }

    /// Put `tag` on all `ids` (or take it off all of them when `on` is false).
    pub fn set_tag(&mut self, ids: &[u32], tag: u32, on: bool) {
        for t in self.tracks.iter_mut().filter(|t| ids.contains(&t.id)) {
            let has = t.tags.contains(&tag);
            if on && !has {
                t.tags.push(tag);
            } else if !on && has {
                t.tags.retain(|x| *x != tag);
            }
        }
    }

    pub fn apply_analysis(&mut self, id: u32, a: &Analysis) {
        if let Some(t) = self.track_mut(id) {
            t.bpm = a.bpm;
            t.duration_s = a.duration_s as f32;
            if a.sample_rate > 0 {
                t.sample_rate = a.sample_rate;
            }
            if t.bit_depth == 0 {
                t.bit_depth = a.bit_depth;
            }
            t.analyzed = true;
        }
    }
}

pub(crate) fn collect_audio(p: &Path, out: &mut Vec<PathBuf>) {
    if p.is_dir() {
        let Ok(rd) = std::fs::read_dir(p) else { return };
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for e in entries {
            if e.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
                continue;
            }
            collect_audio(&e, out);
        }
    } else if is_audio(p) {
        out.push(p.to_path_buf());
    }
}

/// The file with its tags. The format goes by the extension, or by the contents where lofty
/// does not know the extension (`.fla`).
fn tagged_file(path: &Path) -> anyhow::Result<lofty::file::TaggedFile> {
    let probe = lofty::probe::Probe::open(path)?;
    let probe = if probe.file_type().is_some() { probe } else { probe.guess_file_type()? };
    Ok(probe.read()?)
}

/// Raw bytes of the embedded cover picture (front cover preferred).
pub fn extract_artwork(path: &Path) -> Option<Vec<u8>> {
    use lofty::picture::PictureType;
    use lofty::prelude::*;
    let file = tagged_file(path).ok()?;
    let mut best: Option<Vec<u8>> = None;
    for tag in file.tags() {
        for pic in tag.pictures() {
            if pic.pic_type() == PictureType::CoverFront {
                return Some(pic.data().to_vec());
            }
            if best.is_none() {
                best = Some(pic.data().to_vec());
            }
        }
    }
    best
}

/// Read tags and stream properties. Never fails: missing data stays empty.
pub fn read_tags(path: &Path) -> Track {
    use lofty::prelude::*;
    let mut t = Track {
        path: path.to_path_buf(),
        file_size: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        ..Default::default()
    };
    let Ok(file) = tagged_file(path) else {
        t.title = t.display_title();
        return t;
    };
    let props = file.properties();
    t.duration_s = props.duration().as_secs_f32();
    t.sample_rate = props.sample_rate().unwrap_or(44_100);
    t.bit_depth = props.bit_depth().map(u16::from).unwrap_or(16);
    t.bitrate = props.audio_bitrate().or(props.overall_bitrate()).unwrap_or(0);

    if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
        let s = |k: ItemKey| tag.get_string(k).unwrap_or("").trim().to_string();
        t.title = tag.title().map(|x| x.trim().to_string()).unwrap_or_default();
        t.artist = tag.artist().map(|x| x.trim().to_string()).unwrap_or_default();
        t.album = tag.album().map(|x| x.trim().to_string()).unwrap_or_default();
        t.genre = tag.genre().map(|x| x.trim().to_string()).unwrap_or_default();
        t.comment = tag.comment().map(|x| x.trim().to_string()).unwrap_or_default();
        t.track_number = tag.track().unwrap_or(0);
        t.disc_number = tag.disk().unwrap_or(0) as u16;
        t.year = tag.date().map(|d| d.year).unwrap_or(0);
        t.album_artist = s(ItemKey::AlbumArtist);
        t.label = s(ItemKey::Label);
        if t.label.is_empty() {
            t.label = s(ItemKey::Publisher);
        }
        t.remixer = s(ItemKey::Remixer);
        t.composer = s(ItemKey::Composer);
        t.original_artist = s(ItemKey::OriginalArtist);
        t.key = s(ItemKey::InitialKey);
        t.isrc = s(ItemKey::Isrc);
        let bpm = s(ItemKey::Bpm);
        let bpm = if bpm.is_empty() { s(ItemKey::IntegerBpm) } else { bpm };
        t.bpm = bpm.replace(',', ".").parse::<f32>().unwrap_or(0.0);
    }
    if t.title.is_empty() {
        t.title = t.display_title();
    }
    t
}

#[cfg(test)]
mod format_tests {
    use super::*;

    /// rekordbox also takes FLAC as `.fla` and AAC as `.mp4`, here one with a video track.
    #[test]
    fn fla_and_mp4_files_are_read_tagged_and_decoded() {
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes, code) in [("a.fla", &include_bytes!("testdata/tone.fla")[..], 5), ("b.MP4", &include_bytes!("testdata/video.mp4")[..], 4)] {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            assert!(is_audio(&path));
            let mut t = read_tags(&path);
            assert_eq!((t.title.as_str(), t.sample_rate, t.file_type_code()), ("Tone", 44_100, code), "{name}");
            assert!((t.duration_s - 1.0).abs() < 0.1, "{name}: {}", t.duration_s);
            t.title = "Other".into();
            crate::tags::write(&t, &[crate::tags::Field::Title]).unwrap();
            assert_eq!(read_tags(&path).title, "Other", "{name}");
            let cover = {
                let mut b = std::io::Cursor::new(Vec::new());
                image::RgbImage::new(8, 8).write_to(&mut b, image::ImageFormat::Png).unwrap();
                b.into_inner()
            };
            crate::tags::write_artwork(&path, Some(&cover)).unwrap();
            assert_eq!(extract_artwork(&path), Some(cover), "{name}");
            let (mut frames, mut peak) = (0, 0.0f32);
            crate::analysis::decode_file(&path, |s, channels, _| {
                frames += s.len() / channels;
                peak = s.iter().fold(peak, |p, x| p.max(x.abs()));
            })
            .unwrap();
            assert!((43_000..=47_000).contains(&frames) && peak > 0.05, "{name}: {frames} frames, peak {peak}");
        }
    }
}

#[cfg(test)]
mod drive_track_tests {
    use super::*;

    #[test]
    fn drive_tracks_are_found_but_never_saved() {
        let dir = tempfile::tempdir().unwrap();
        let mut lib = Library::open(dir.path()).unwrap();
        let t = Track { path: "/Volumes/USB/Contents/a.mp3".into(), title: "A".into(), ..Default::default() };
        let a = Analysis { bpm: 128.0, ..Default::default() };
        let id = lib.add_drive_track(t.clone(), a.clone());
        assert!(Library::is_drive_track(id));
        assert_eq!(lib.add_drive_track(t, a), id, "the same file keeps its id");
        assert_eq!(lib.track(id).unwrap().title, "A");
        assert!(lib.track(id).unwrap().analyzed);
        assert_eq!(lib.load_analysis(id).unwrap().bpm, 128.0);
        lib.track_mut(id).unwrap().rating = 3;
        lib.store_analysis(id, &Analysis::default()).unwrap();
        lib.record_play(id);
        lib.save().unwrap();
        assert!(!dir.path().join("analysis").join(format!("{id}.json")).exists());
        let back = Library::open(dir.path()).unwrap();
        assert!(back.track(id).is_none());
        assert!(back.tracks.is_empty() && back.history.iter().all(|h| h.track_ids.is_empty()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_items_orders_one_folder_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let mut lib = Library::open(dir.path()).unwrap();
        lib.create_node("beta", 0, false);
        let f = lib.create_node("Folder", 0, true);
        lib.create_node("z", f, false);
        lib.create_node("Alpha", 0, false);
        lib.create_node("a", f, false);
        lib.sort_children(0);
        let names = |lib: &Library, p| lib.children(p).iter().map(|x| x.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&lib, 0), ["Alpha", "beta", "Folder"]);
        assert_eq!(names(&lib, f), ["z", "a"], "what is inside a folder keeps its order");
    }

    #[test]
    fn failed_analysis_write_preserves_track() {
        let dir = tempfile::tempdir().unwrap();
        let mut lib = Library::open(dir.path()).unwrap();
        let id = lib.add_track(Track::default());
        std::fs::create_dir(lib.analysis_path(id)).unwrap();
        let mut a = Analysis { bpm: 120.0, ..Default::default() };
        assert!(lib.save_analysis_result(id, &mut a).is_err());
        assert!(!lib.track(id).unwrap().analyzed);
        assert_eq!(lib.track(id).unwrap().bpm, 0.0);
    }

    #[test]
    fn import_paths_adds_each_file_once_per_batch() {
        let temp = tempfile::tempdir().unwrap();
        let music = temp.path().join("music");
        std::fs::create_dir(&music).unwrap();
        let song = music.join("song.wav");
        std::fs::write(&song, []).unwrap();
        let mut library = Library::open(&temp.path().join("library")).unwrap();

        let added = library.import_paths(&[music, song]);

        assert_eq!(added.len(), 1);
        assert_eq!(library.tracks.len(), 1);
        assert_eq!(library.tracks[0].id, added[0]);
    }
}

#[cfg(test)]
mod bank_tests {
    use super::*;

    #[test]
    fn older_bank_lists_get_their_slots_and_gaps_stay() {
        let dir = tempfile::tempdir().unwrap();
        let old = r#"{"hot_cue_banks":[{"id":1,"name":"Drops","entries":[{"track_id":7,"time_ms":10},{"track_id":8,"time_ms":20},{"track_id":7,"time_ms":30}]}]}"#;
        let mut json: serde_json::Value = serde_json::to_value(Library::default()).unwrap();
        json["hot_cue_banks"] = serde_json::from_str::<serde_json::Value>(old).unwrap()["hot_cue_banks"].clone();
        std::fs::write(dir.path().join("library.json"), json.to_string()).unwrap();
        let mut lib = Library::open(dir.path()).unwrap();
        let slots = |lib: &Library| lib.hot_cue_banks[0].entries.iter().map(|e| (e.slot, e.time_ms)).collect::<Vec<_>>();
        assert_eq!(slots(&lib), [(1, 10), (2, 20), (3, 30)]);
        lib.remove_tracks(&HashSet::from([8]));
        assert_eq!(slots(&lib), [(1, 10), (3, 30)], "C stays on C");
        lib.save().unwrap();
        lib = Library::open(dir.path()).unwrap();
        assert_eq!(slots(&lib), [(1, 10), (3, 30)]);
        let cue = |t| BankEntry { slot: 0, track_id: 9, time_ms: t, loop_end_ms: None, comment: String::new() };
        assert_eq!(lib.add_to_bank(1, (0..9).map(|i| cue(100 + i)).collect()), 6);
        assert_eq!(slots(&lib)[..4], [(1, 10), (2, 100), (3, 30), (4, 101)], "free slots are filled");
    }

    #[test]
    fn bank_folders_move_and_go_with_what_is_in_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut lib = Library::open(dir.path()).unwrap();
        let outer = lib.create_bank_node("Outer", 0, true);
        let inner = lib.create_bank_node("Inner", 0, true);
        let list = lib.create_bank("Drops");
        assert!(lib.move_bank(inner, outer) && lib.move_bank(list, inner));
        assert!(!lib.move_bank(outer, inner) && !lib.move_bank(outer, outer), "not into itself");
        assert_eq!(lib.bank_folder_path(list), ["Outer", "Inner"]);
        assert_eq!(lib.banks_under(outer), [list]);
        std::fs::create_dir_all(dir.path().join("artwork")).unwrap();
        std::fs::write(lib.bank_artwork_path(list), b"x").unwrap();
        lib.delete_bank(outer);
        assert!(lib.hot_cue_banks.is_empty() && !lib.bank_artwork_path(list).exists());
    }
}
