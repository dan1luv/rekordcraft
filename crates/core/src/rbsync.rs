//! Two-way sync with rekordbox's own library, as rbxport keeps one library with rekordbox.
//!
//! rekordcraft keeps its own library (`library.json`), mirrored from rekordbox's `master.db`
//! by [`crate::library::Library::sync_rekordbox`]. This module adds the way back: what is
//! edited here is written into `master.db`, so rekordbox shows it too.
//!
//! **What both last agreed on.** [`Base`] is the state the two libraries last shared: what was
//! read from rekordbox, or written to it. An item that differs from it here was changed here
//! and is written to rekordbox ([`write`]); one that differs in rekordbox was changed there and
//! is taken from rekordbox on the next read. When both changed the same item, rekordbox's
//! wins. Items: a track's rating, colour and comment, its cues (hot cues, memory cues, loops,
//! their names, the Active Loop) and its beat grid; a playlist's or folder's name, parent and
//! place among its siblings; a playlist's tracks and their order; a track's tags (title,
//! artist, album, genre, label, remixer, composer, key, year, track and disc number); the My
//! Tag categories' names, their tags (made, renamed, moved, deleted) and each track's My Tags;
//! the pairs of tracks marked as a good match.
//!
//! **Tags** follow rbxport's `set_field`: text and numbers go into the track's row; artist,
//! album, genre, label, remixer and composer point at a row of `djmdArtist`, `djmdAlbum`,
//! `djmdGenre` or `djmdLabel` found by its name, made when there is none (an empty one points
//! at `""`); the key at the `djmdKey` row of that key, made in the same way. **My Tags**:
//! categories and tags are rows of `djmdMyTag` (a tag's id a random number from 5 up, `Seq`
//! from 1), a track's tags rows of `djmdSongMyTag` (`TrackNo` the tag's next number).
//!
//! **Good matches** (the Matching button) are rows of `djmdRecommendLike`: the two tracks'
//! ids in either order, `LikeRate` left empty, and the time the pair was made in milliseconds
//! since 1970, its upper and lower 32 bits in `DataCreatedH` and `DataCreatedL`. Read off
//! rekordbox's code; no row it wrote itself was at hand to compare with.
//!
//! **Cues** live in `djmdCue` only (rbxport writes no analysis file for them). A cue whose slot,
//! start and end are unchanged keeps its row; others are added or deleted.
//! New rows are shaped like rekordbox's own: a decimal id below 2³², `InFrame` = ms × 0.15
//! (150 frames a second), `OutMsec` −1 and `OutFrame` 0 without a loop, the MPEG fields,
//! `CueMicrosec` and `BeatLoopSize` 0, `Color` 255 on a memory cue and −1 on a hot one,
//! `ColorTableIndex` 0 (the slot's default colour), the track's `UUID` as `ContentUUID`. A
//! cue's own colour is a memory cue's `Color` (0–7) or a hot cue's `ColorTableIndex`.
//!
//! **Beat grids** live in the track's analysis files under rekordbox's `share` folder: the
//! `.DAT`'s `PQTZ` is replaced, the `.EXT`'s extended grid `PQT2` is emptied as rekordbox
//! empties it on an edit, both files are copied aside first, and the row's `BPM` and
//! `AnalysisUpdated` (its first character moved on by one, as rekordbox's own
//! `modifyAnalysisUpdated` does) are set in the same transaction as the rest; if that fails,
//! the files are put back.
//!
//! **A track added here** ([`add_tracks`]) gets a row of `djmdContent` once it is analysed: a
//! decimal id below 2²⁸ (its `MasterSongID` too), the path with `/`, the file's facts, the
//! library's and the computer's ids from `djmdProperty`, `HotCueAutoLoad` and
//! `DeliveryControl` "on", `ExtInfo` "null". What can be edited (tags, rating, cues, My Tags,
//! playlists) follows as edits of an empty track. Its analysis files go to
//! `share/PIONEER/USBANLZ/<first 3 of its UUID>/<the rest>/`, without cues, with `Analysed`
//! 105 and `ContentLink` 0x2C0600 as rbxport registers its own; the cover in three sizes to the
//! same place under `share/PIONEER/Artwork`. The rows of `contentFile` and `contentCue` are
//! left to rekordbox. A file its library already has is linked, and taken as it is there.
//!
//! **A playlist's picture** (read off a library where rekordbox 7 had set one): the picture at
//! `share/PIONEER/Artwork/<first 3 of the playlist's UUID>/<the rest>/artwork.jpg` with an
//! 80-pixel `artwork_s.jpg`, `djmdPlaylist.ImagePath`, and a row of `imageFile` whose id is
//! `djmdPlaylist_<UUID>_<the path, percent-encoded>`, with the file's MD5 and size. Taking a
//! picture off deletes the files (their folder stays) and the `imageFile` row, and empties
//! `ImagePath`; a row the cloud already has is marked deleted instead, as others are.
//!
//! **How it writes**, following rbxport's `rbl-db/src/write.rs` (Copyright (C) the rbxport
//! authors, GPL-2.0-or-later), whose row shapes were read off real libraries:
//! - only while neither rekordbox nor its agent runs, checked right before writing;
//! - a copy of the library (`VACUUM INTO`) before the first write of a session, the last five
//!   kept;
//! - everything in one transaction: all of it lands, or none;
//! - every changed row gets the next `rb_local_usn` from the shared counter (the highest of
//!   `agentRegistry.localUpdateCount` and every synced table's `rb_local_usn`, plus one), and
//!   `updated_at` in UTC with `+00:00`; the counter is set to the last one used;
//! - new rows: `rb_data_status`, `rb_local_data_status`, `rb_local_synced` 0, `usn` NULL, a
//!   random decimal id below 2³² (playlists) or a UUID (memberships), a v4 `UUID`;
//! - deleting sets `rb_local_deleted = 1` and nothing else, on the playlist, everything under
//!   it, and their memberships;
//! - `Seq` is the order of a parent's children, renumbered from 0 when it changes; a playlist's
//!   `TrackNo` runs from 1. Only rows whose values move are touched.

use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::library::Library;
use crate::rbxml::{RbCollection, RbNode, RbTrack};

/// `ParentID` of a top-level playlist or folder.
pub const ROOT: &str = "root";

/// The fields of a track that are synced both ways.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackFields {
    pub rating: u8,
    /// 0 none, 1..8 Pink … Purple.
    pub color: u8,
    pub comment: String,
}

impl TrackFields {
    pub fn of_rb(t: &RbTrack) -> Self {
        TrackFields { rating: t.rating, color: t.color, comment: t.comment.clone() }
    }
}

/// A playlist or folder as both libraries see it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub name: String,
    /// The parent's rekordbox id, or [`ROOT`].
    pub parent: String,
    pub folder: bool,
    /// Place among the parent's playlists and folders.
    pub index: usize,
    /// rekordbox ids of the playlist's tracks, in order.
    pub tracks: Vec<String>,
}

/// What the two libraries last agreed on, by rekordbox's ids.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Base {
    /// Tracks rekordbox has and this library does not, as their files were not found (a drive
    /// that is not connected). They are left out of `playlists`, and stay where they are in
    /// rekordbox's. `None` in snapshots from before this was kept.
    #[serde(default)]
    pub absent: Option<BTreeSet<String>>,
    /// Older snapshots must be read again before local tag values can be written.
    #[serde(default)]
    pub information_fields: bool,
    pub tracks: BTreeMap<String, TrackFields>,
    pub playlists: BTreeMap<String, Node>,
    /// Each track's cues, in a fixed order.
    #[serde(default)]
    pub cues: BTreeMap<String, Vec<CueKey>>,
    /// Each track's beat grid, as tempo sections.
    #[serde(default)]
    pub grids: BTreeMap<String, Vec<crate::analysis::GridSection>>,
    /// Each track's tags.
    #[serde(default)]
    pub fields: BTreeMap<String, TagFields>,
    /// My Tag categories: their names.
    #[serde(default)]
    pub categories: BTreeMap<String, String>,
    /// My Tags: their category, name and place in it.
    #[serde(default)]
    pub my_tags: BTreeMap<String, TagNode>,
    /// Each track's My Tags, sorted.
    #[serde(default)]
    pub track_tags: BTreeMap<String, Vec<String>>,
    /// Pairs marked as a good match, ids in order; none in a base from before they were kept.
    #[serde(default)]
    pub matching: Option<BTreeSet<(String, String)>>,
}

/// A pair of ids in a fixed order.
fn pair(a: &str, b: &str) -> (String, String) {
    (a.min(b).to_owned(), a.max(b).to_owned())
}

/// A track's tags that are synced both ways.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagFields {
    pub title: String,
    pub artist: String,
    pub album: String,
    #[serde(default)]
    pub album_artist: String,
    #[serde(default)]
    pub original_artist: String,
    #[serde(default)]
    pub lyricist: String,
    #[serde(default)]
    pub release_date: String,
    #[serde(default)]
    pub dj_play_count: u32,
    #[serde(default)]
    pub hot_cue_auto_load: bool,
    pub genre: String,
    pub label: String,
    pub remixer: String,
    pub composer: String,
    /// Classic notation (`Am`), or empty.
    pub key: String,
    pub year: u16,
    pub track_number: u32,
    pub disc_number: u16,
}

impl TagFields {
    /// Keep the previous conflict rule for the original group of tags. A newly read
    /// play count (or a field absent in older snapshots) must not discard a local title.
    pub(crate) fn merged(mut self, remote: Self, base: Option<&Base>, id: &str) -> Self {
        let Some(base) = base else { return remote };
        let Some(old) = base.fields.get(id) else { return remote };
        let mut previous = old.clone();
        macro_rules! information {
            ($($field:ident),*) => {
                $(
                    if !base.information_fields || old.$field != remote.$field {
                        self.$field = remote.$field.clone();
                    }
                    previous.$field = remote.$field.clone();
                )*
            };
        }
        information!(album_artist, original_artist, lyricist, release_date, dj_play_count, hot_cue_auto_load);
        if previous == remote {
            self
        } else {
            remote
        }
    }


    pub fn of_rb(t: &RbTrack) -> Self {
        TagFields {
            title: t.title.clone(),
            artist: t.artist.clone(),
            album: t.album.clone(),
            album_artist: t.album_artist.clone(),
            original_artist: t.original_artist.clone(),
            lyricist: t.lyricist.clone(),
            release_date: t.release_date.clone(),
            dj_play_count: t.dj_play_count,
            hot_cue_auto_load: t.hot_cue_auto_load,
            genre: t.genre.clone(),
            label: t.label.clone(),
            remixer: t.remixer.clone(),
            composer: t.composer.clone(),
            key: if t.key.is_empty() { String::new() } else { crate::key::classic(&t.key) },
            year: t.year,
            track_number: t.track_number,
            disc_number: t.disc_number,
        }
    }
    pub fn of_track(t: &crate::library::Track) -> Self {
        TagFields {
            title: t.title.clone(),
            artist: t.artist.clone(),
            album: t.album.clone(),
            album_artist: t.album_artist.clone(),
            original_artist: t.original_artist.clone(),
            lyricist: t.lyricist.clone(),
            release_date: t.release_date.clone(),
            dj_play_count: t.dj_play_count,
            hot_cue_auto_load: t.hot_cue_auto_load,
            genre: t.genre.clone(),
            label: t.label.clone(),
            remixer: t.remixer.clone(),
            composer: t.composer.clone(),
            key: t.key.clone(),
            year: t.year,
            track_number: t.track_number,
            disc_number: t.disc_number,
        }
    }
    pub fn put(&self, t: &mut crate::library::Track) {
        t.title = self.title.clone();
        t.artist = self.artist.clone();
        t.album = self.album.clone();
        t.album_artist = self.album_artist.clone();
        t.original_artist = self.original_artist.clone();
        t.lyricist = self.lyricist.clone();
        t.release_date = self.release_date.clone();
        t.dj_play_count = self.dj_play_count;
        t.hot_cue_auto_load = self.hot_cue_auto_load;
        t.genre = self.genre.clone();
        t.label = self.label.clone();
        t.remixer = self.remixer.clone();
        t.composer = self.composer.clone();
        t.key = self.key.clone();
        t.year = self.year;
        t.track_number = self.track_number;
        t.disc_number = self.disc_number;
    }
}

/// A My Tag as both libraries see it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagNode {
    /// The category's rekordbox id.
    pub category: String,
    pub name: String,
    pub index: usize,
}

/// A cue as both libraries hold it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CueKey {
    /// 0 a memory cue, 1.. hot cue A, B, …
    pub hot: u32,
    pub start_ms: u32,
    pub end_ms: Option<u32>,
    pub comment: String,
    pub active: bool,
    /// As [`crate::anlz::Cue::color`].
    #[serde(default)]
    pub color: u8,
}

/// A track's cues in a fixed order.
pub fn cue_keys(cues: &[crate::anlz::Cue]) -> Vec<CueKey> {
    let mut k: Vec<CueKey> = cues
        .iter()
        .map(|c| CueKey { hot: c.hot_cue, start_ms: c.time_ms, end_ms: c.loop_end_ms, comment: c.comment.clone(), active: c.active_loop && c.hot_cue == 0, color: c.color })
        .collect();
    k.sort();
    k
}

/// Two grids are the same within a millisecond and a hundredth of a BPM (what the files hold).
pub fn same_grid(a: &[crate::analysis::GridSection], b: &[crate::analysis::GridSection]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.start_ms - y.start_ms).abs() < 1.5 && (x.bpm - y.bpm).abs() < 0.006 && x.number == y.number)
}

impl Base {
    /// rekordbox's side, as read.
    pub fn from_rb(rb: &RbCollection) -> Base {
        let mut b = Base {
            information_fields: true,
            tracks: rb.tracks.iter().map(|t| (t.id.clone(), TrackFields::of_rb(t))).collect(),
            matching: Some(rb.matching.iter().map(|(a, b)| pair(a, b)).collect()),
            cues: rb.tracks.iter().map(|t| (t.id.clone(), cue_keys(&t.cues))).collect(),
            grids: rb.tracks.iter().filter(|t| !t.grid.is_empty()).map(|t| (t.id.clone(), t.grid.clone())).collect(),
            fields: rb.tracks.iter().map(|t| (t.id.clone(), TagFields::of_rb(t))).collect(),
            categories: rb.my_tags.iter().map(|c| (c.id.clone(), c.name.clone())).collect(),
            my_tags: rb
                .my_tags
                .iter()
                .flat_map(|c| c.tags.iter().enumerate().map(|(index, (id, name))| (id.clone(), TagNode { category: c.id.clone(), name: name.clone(), index })))
                .collect(),
            track_tags: rb
                .tracks
                .iter()
                .map(|t| {
                    let mut v = t.my_tags.clone();
                    v.sort();
                    (t.id.clone(), v)
                })
                .collect(),
            ..Default::default()
        };
        fn walk(nodes: &[RbNode], parent: &str, out: &mut BTreeMap<String, Node>) {
            for (index, n) in nodes.iter().enumerate() {
                out.insert(n.id.clone(), Node { name: n.name.clone(), parent: parent.to_owned(), folder: n.folder, index, tracks: if n.folder { Vec::new() } else { n.keys.clone() } });
                walk(&n.children, &n.id, out);
            }
        }
        walk(&rb.playlists, ROOT, &mut b.playlists);
        b
    }

    /// Note the tracks that did not come in here, and compare the playlists without them.
    pub(crate) fn leave_out_absent(&mut self, here: impl Fn(&str) -> bool) {
        for n in self.playlists.values_mut() {
            n.tracks.retain(|t| here(t));
        }
        self.absent = Some(self.tracks.keys().filter(|t| !here(t)).cloned().collect());
    }
}

/// A playlist or folder made here that rekordbox does not have yet.
#[derive(Debug, Clone, PartialEq)]
pub struct NewNode {
    /// Its id here.
    pub id: u32,
    pub name: String,
    pub folder: bool,
    /// The parent: a rekordbox id or [`ROOT`], or (made here too) its id here.
    pub parent: Result<String, u32>,
    pub index: usize,
    pub tracks: Vec<String>,
}

/// This library's side: what rekordbox should hold.
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    /// Linked tracks and playlists, as [`Base`] would hold them.
    pub state: Base,
    /// Playlists and folders made here, parents before children.
    pub new: Vec<NewNode>,
    /// Beat grids edited here: (rekordbox id, the beats).
    pub grids: Vec<(String, Vec<crate::analysis::Beat>)>,
    /// My Tags made here: (id here, category's rekordbox id, name, place).
    pub new_tags: Vec<(u32, String, String, usize)>,
    /// Each linked track's My Tags: rekordbox's id, or (made here) the id here.
    pub track_tags: BTreeMap<String, Vec<Result<String, u32>>>,
    /// Pictures chosen or taken off here: (the playlist's id here, its rekordbox id if it has
    /// one, the JPEG, or none: taken off).
    pub artwork: Vec<(u32, Option<String>, Option<Vec<u8>>)>,
    /// Tracks added here. The rest of `Wanted` calls one [`NewTrack::key`].
    pub new_tracks: Vec<NewTrack>,
}

/// A track of this library that rekordbox's does not have.
#[derive(Debug, Clone)]
pub struct NewTrack {
    pub track: crate::library::Track,
    /// Its stored analysis, and when that was last changed (see [`Library::rekordbox_changes`]).
    analysis: PathBuf,
    seen: u64,
}

impl NewTrack {
    /// What stands for its rekordbox id until it has one.
    fn key(id: u32) -> String {
        format!("new:{id}")
    }
}

/// At most this many tracks are added in one go; the rest follow in the next ones.
const NEW_TRACKS: usize = 100;

impl Wanted {
    /// Good matches to add to rekordbox and to take off there. A pair with a track that is not
    /// here stays in rekordbox.
    fn matching_changes(&self, base: &Base) -> (Pairs, Pairs) {
        let (ours, agreed) = (self.state.matching.clone().unwrap_or_default(), base.matching.clone().unwrap_or_default());
        let here = |id: &String| self.state.tracks.contains_key(id);
        let off = agreed.difference(&ours).filter(|(a, b)| here(a) && here(b)).cloned().collect();
        (ours.difference(&agreed).cloned().collect(), off)
    }

    /// Whether anything differs from `base`: there is something to write.
    pub fn differs(&self, base: &Base) -> bool {
        !self.new.is_empty()
            || !self.new_tracks.is_empty()
            || !self.grids.is_empty()
            || !self.artwork.is_empty()
            || self.matching_changes(base) != Default::default()
            || self.state.tracks.iter().any(|(k, v)| base.tracks.get(k) != Some(v))
            || self.state.cues.iter().any(|(k, v)| base.cues.get(k).is_some_and(|b| b != v))
            || self.state.playlists != base.playlists
            || !self.new_tags.is_empty()
            || self.state.fields.iter().any(|(k, v)| base.fields.get(k).is_some_and(|b| b != v))
            || self.state.categories.iter().any(|(k, v)| base.categories.get(k).is_some_and(|b| b != v))
            || self.state.my_tags != base.my_tags
            || self.track_tags.iter().any(|(k, v)| v.iter().any(Result::is_err) || base.track_tags.get(k).is_some_and(|b| *b != sorted_ok(v)))
    }
}

/// What rekordbox should hold according to this library: linked tracks' fields, and the
/// playlist tree (intelligent playlists, which are rules here, stay out of it).
pub fn wanted(lib: &Library) -> Wanted {
    let mut w = Wanted::default();
    w.state.information_fields = true;
    let mut content: HashMap<u32, String> = HashMap::new();
    for t in lib.tracks.iter().filter(|t| t.rekordbox_id.is_none() && t.analyzed && !t.capture && t.file_type_code() != 0) {
        if w.new_tracks.len() == NEW_TRACKS {
            break;
        }
        let analysis = lib.analysis_path(t.id);
        if let Some(seen) = modified_ms(&analysis).filter(|_| t.path.is_file()) {
            content.insert(t.id, NewTrack::key(t.id));
            w.new_tracks.push(NewTrack { track: t.clone(), analysis, seen });
        }
    }
    for t in &lib.tracks {
        if let Some(rb) = content.get(&t.id).or(t.rekordbox_id.as_ref()).cloned() {
            w.state.tracks.insert(rb.clone(), TrackFields { rating: t.rating, color: t.color, comment: t.comment.clone() });
            w.state.cues.insert(rb.clone(), cue_keys(&t.cues));
            let mut fields = TagFields::of_track(t);
            // As rekordbox sets it for a track it adds.
            fields.hot_cue_auto_load |= t.rekordbox_id.is_none();
            w.state.fields.insert(rb.clone(), fields);
            content.insert(t.id, rb);
        }
    }
    w.state.matching = Some(lib.matching.iter().filter_map(|(a, b)| Some(pair(content.get(a)?, content.get(b)?))).collect());
    // rekordbox makes its CUE Analysis Playlist itself: ours would be a second one.
    let pushable = |p: &&crate::library::Playlist| p.smart.is_none() && (p.rekordbox_id.is_some() || p.is_folder || p.name != crate::library::CUE_PLAYLIST);
    fn walk(lib: &Library, parent: u32, rb_parent: Result<String, u32>, content: &HashMap<u32, String>, w: &mut Wanted, pushable: &dyn Fn(&&crate::library::Playlist) -> bool) {
        for (index, p) in lib.children(parent).into_iter().filter(|p| pushable(p)).enumerate() {
            let tracks: Vec<String> = if p.is_folder { Vec::new() } else { p.track_ids.iter().filter_map(|id| content.get(id).cloned()).collect() };
            let me = match (&p.rekordbox_id, &rb_parent) {
                (Some(rb), Ok(parent)) => {
                    w.state.playlists.insert(rb.clone(), Node { name: p.name.clone(), parent: parent.clone(), folder: p.is_folder, index, tracks });
                    Ok(rb.clone())
                }
                _ => {
                    w.new.push(NewNode { id: p.id, name: p.name.clone(), folder: p.is_folder, parent: rb_parent.clone(), index, tracks });
                    Err(p.id)
                }
            };
            if p.is_folder {
                walk(lib, p.id, me, content, w, pushable);
            }
        }
    }
    walk(lib, 0, Ok(ROOT.to_owned()), &content, &mut w, &pushable);
    for p in lib.playlists.iter().filter(|p| p.artwork_edited && p.editable()) {
        match std::fs::read(lib.playlist_artwork_path(p.id)) {
            Ok(jpeg) => w.artwork.push((p.id, p.rekordbox_id.clone(), Some(jpeg))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && p.rekordbox_artwork.is_some() => w.artwork.push((p.id, p.rekordbox_id.clone(), None)),
            Err(_) => {}
        }
    }
    // My Tags of the categories linked to rekordbox's.
    let mut tag_ref: HashMap<u32, Result<String, u32>> = HashMap::new();
    for c in &lib.my_tags {
        let Some(cat) = &c.rekordbox_id else { continue };
        w.state.categories.insert(cat.clone(), c.name.clone());
        for (index, t) in c.tags.iter().enumerate() {
            match &t.rekordbox_id {
                Some(rb) => {
                    w.state.my_tags.insert(rb.clone(), TagNode { category: cat.clone(), name: t.name.clone(), index });
                    tag_ref.insert(t.id, Ok(rb.clone()));
                }
                None => {
                    w.new_tags.push((t.id, cat.clone(), t.name.clone(), index));
                    tag_ref.insert(t.id, Err(t.id));
                }
            }
        }
    }
    for t in &lib.tracks {
        if let Some(rb) = content.get(&t.id) {
            w.track_tags.insert(rb.clone(), t.tags.iter().filter_map(|id| tag_ref.get(id).cloned()).collect());
        }
    }
    w
}

/// When a file was last changed, in milliseconds since 1970.
fn modified_ms(path: &Path) -> Option<u64> {
    let m = std::fs::metadata(path).ok()?;
    Some(m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64))
}

/// The rekordbox ids of a track's My Tags, sorted (ones not yet in rekordbox left out).
fn sorted_ok(v: &[Result<String, u32>]) -> Vec<String> {
    let mut s: Vec<String> = v.iter().filter_map(|x| x.as_ref().ok().cloned()).collect();
    s.sort();
    s
}

type Pairs = Vec<(String, String)>;

/// What a write did.
#[derive(Debug, Default)]
pub struct Written {
    /// Playlists and folders made in rekordbox: (id here, rekordbox id).
    pub created: Vec<(u32, String)>,
    /// What the two libraries now agree on.
    pub base: Base,
    /// Rows written.
    pub rows: usize,
    /// The copy of rekordbox's library taken before writing, if one was.
    pub backup: Option<PathBuf>,
    /// Beat grids written: (rekordbox id, its sections).
    pub grids: Vec<(String, Vec<crate::analysis::GridSection>)>,
    /// My Tags made in rekordbox: (id here, rekordbox id).
    pub created_tags: Vec<(u32, String)>,
    /// Playlists' pictures written: (id here, the picture's MD5, or none: taken off).
    pub artwork: Vec<(u32, Option<String>)>,
    /// Tracks now in rekordbox.
    pub tracks: Vec<LinkedTrack>,
    /// rekordbox had some of the tracks already: its library should be read again.
    pub read_again: bool,
}

/// A track of this library that rekordbox's now has, or had already.
#[derive(Debug, Clone)]
pub struct LinkedTrack {
    /// Its id here and in rekordbox.
    pub id: u32,
    pub content: String,
    /// Its row was made here.
    pub made: bool,
    seen: u64,
}

/// Whether rekordbox or its agent is running: while either is, rekordbox's library is left
/// alone (rekordbox holds its write-ahead log, and the agent syncs it with the cloud).
pub fn rekordbox_running() -> bool {
    #[cfg(windows)]
    {
        let out = std::process::Command::new("tasklist").args(["/FO", "CSV", "/NH"]).output();
        return match out {
            Ok(o) => {
                let s = String::from_utf8_lossy(&o.stdout).to_ascii_lowercase();
                s.contains("\"rekordbox.exe\"") || s.contains("\"rekordboxagent.exe\"")
            }
            // Unknown: assume it runs, so nothing is written.
            Err(_) => true,
        };
    }
    #[cfg(not(windows))]
    {
        ["rekordbox", "rekordboxAgent"].iter().any(|name| {
            std::process::Command::new("pgrep").args(["-x", name]).output().map(|o| o.status.success()).unwrap_or(true)
        })
    }
}

/// Write what differs from `base` into rekordbox's library at `loc`. Refused while rekordbox
/// runs. Analysis files are copied under `backup_dir/anlz` before they are rewritten;
/// `copy_db`: the library itself is copied there first too (the first write of a session).
pub fn write(loc: &crate::masterdb::Location, wanted: &Wanted, base: &Base, backup_dir: &Path, copy_db: bool) -> Result<Written> {
    if rekordbox_running() {
        bail!("rekordbox is running; changes go to its library once it is closed");
    }
    let mut conn = Connection::open(&loc.db).with_context(|| format!("open {}", loc.db.display()))?;
    conn.pragma_update(None, "key", &loc.passphrase)?;
    conn.query_row("select count(*) from sqlite_master", [], |r| r.get::<_, i64>(0)).context("rekordbox library: wrong key")?;
    let backup = if copy_db { Some(back_up(&conn, backup_dir)?) } else { None };
    let files = Files { share: loc.share.clone(), backup: backup_dir.join("anlz") };
    let mut out = apply(&mut conn, wanted, base, Some(&files))?;
    out.backup = backup;
    Ok(out)
}

/// A standalone copy of the library (`VACUUM INTO`, which includes what is still in the
/// write-ahead log); the last five are kept.
fn back_up(conn: &Connection, dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let stamp = chrono::Utc::now().format("%Y-%m-%d-%H%M%S%3f");
    let target = dir.join(format!("master-{stamp}.db"));
    conn.execute("VACUUM main INTO ?1", [target.to_string_lossy().as_ref()]).context("copy rekordbox's library")?;
    let mut copies: Vec<PathBuf> = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("master-") && n.ends_with(".db")))
        .collect();
    copies.sort();
    while copies.len() > 5 {
        let _ = std::fs::remove_file(copies.remove(0));
    }
    Ok(target)
}

/// The time as rekordbox stores it: UTC with `+00:00`.
fn stamp() -> String {
    chrono::Utc::now().format("%Y-%m-%d %H:%M:%S%.3f +00:00").to_string()
}

/// Random numbers for ids, seeded from the clock and the process.
struct Rng(u64);

impl Rng {
    fn new() -> Rng {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        Rng(t ^ (u64::from(std::process::id()) << 32) | 1)
    }
    fn next(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn numeric_id(&mut self) -> String {
        (self.next() % (1 << 32)).max(1).to_string()
    }
    fn uuid4(&mut self) -> String {
        let mut b = [0u8; 16];
        b[..8].copy_from_slice(&self.next().to_be_bytes());
        b[8..].copy_from_slice(&self.next().to_be_bytes());
        b[6] = (b[6] & 0x0f) | 0x40;
        b[8] = (b[8] & 0x3f) | 0x80;
        let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
        format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
    }
}

/// The shared change counter: the next `rb_local_usn`.
fn next_usn(c: &Connection) -> Result<i64> {
    let mut highest: i64 = c
        .query_row("SELECT COALESCE(int_1, 0) FROM agentRegistry WHERE registry_id = 'localUpdateCount'", [], |r| r.get(0))
        .optional()?
        .context("rekordbox's library has no change counter")?;
    for table in ["djmdMixerParam", "djmdContent", "djmdPlaylist", "djmdSongPlaylist", "djmdSongHotCueBanklist", "imageFile"] {
        let exists: i64 = c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1", [table], |r| r.get(0))?;
        if exists > 0 {
            let max: i64 = c.query_row(&format!("SELECT COALESCE(MAX(rb_local_usn), 0) FROM {table}"), [], |r| r.get(0))?;
            highest = highest.max(max);
        }
    }
    Ok(highest + 1)
}

/// Where the tracks' analysis files are, and where they are copied before being rewritten.
pub(crate) struct Files {
    pub share: PathBuf,
    pub backup: PathBuf,
}

/// A cue's colour from `djmdCue`'s `Kind`, `Color` and `ColorTableIndex`.
pub(crate) fn cue_color(kind: i64, color: Option<i64>, table: Option<i64>) -> u8 {
    let memory = kind == 0 || kind == 4;
    let n = if memory { color.map_or(0, |c| c.saturating_add(1)) } else { table.unwrap_or(0) };
    crate::cue_color::valid(u32::from(!memory), u8::try_from(n).unwrap_or(0))
}

/// `djmdCue.Color` for a memory cue's colour.
fn memory_color(color: u8) -> i64 {
    if color == 0 { 255 } else { i64::from(color) - 1 }
}

/// rekordbox's `djmdCue.Kind` for a cue: 0 a memory cue, 4 the memory loop that is the track's
/// Active Loop, 1–3 hot cues A–C, 5–9 D–H.
fn cue_kind(c: &CueKey) -> i64 {
    match c.hot {
        0 if c.active && c.end_ms.is_some() => 4,
        0 => 0,
        h @ 1..=3 => i64::from(h),
        h => i64::from(h) + 1,
    }
}

/// The id of the row of `table` whose `column` is `name` (one `matches` accepts, when there are
/// several spellings, as keys have), made when there is none, as rbxport's `intern` makes one;
/// empty for an empty name.
#[allow(clippy::too_many_arguments)]
fn intern(tx: &Connection, table: &str, column: &str, name: &str, album_artist: Option<&str>, rng: &mut Rng, now: &str, usn: &mut i64, matches: impl Fn(&str) -> bool) -> Result<String> {
    if name.is_empty() && album_artist.unwrap_or_default().is_empty() {
        return Ok(String::new());
    }
    // Albums are shared. Reuse only the same (name, artist) pair, never edit a shared row.
    let filter = if album_artist.is_some() { "COALESCE(AlbumArtistID, '') = ?3" } else { "?3 IS NULL" };
    let mut st = tx.prepare(&format!("SELECT ID, {column} FROM {table} WHERE rb_local_deleted = 0 AND ({column} = ?1 OR ?2) AND {filter}"))?;
    let rows: Vec<(String, String)> = st.query_map(params![name, table == "djmdKey", album_artist], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))?.collect::<rusqlite::Result<_>>()?;
    drop(st);
    if let Some((id, _)) = rows.iter().find(|(_, n)| n == name).or_else(|| rows.iter().find(|(_, n)| matches(n))) {
        return Ok(id.clone());
    }
    let id = loop {
        let id = rng.numeric_id();
        let taken: i64 = tx.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE ID = ?1"), [&id], |r| r.get(0))?;
        if taken == 0 {
            break id;
        }
    };
    let u = *usn;
    *usn += 1;
    tx.execute(
        &format!(
            "INSERT INTO {table} (ID, {column}, UUID, rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, usn, rb_local_usn, created_at, updated_at)
             VALUES (?1, ?2, ?3, 0, 0, 0, 0, NULL, ?4, ?5, ?5)"
        ),
        params![id, name, rng.uuid4(), u, now],
    )?;
    if let Some(artist) = album_artist {
        tx.execute("UPDATE djmdAlbum SET AlbumArtistID = ?1 WHERE ID = ?2", params![artist, id])?;
    }
    Ok(id)
}

/// Write `bytes` to `path` through a temporary file beside it, so a crash leaves the old file
/// or the new one.
fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("rekordcraft-tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Give the playlist `id` a picture, or take it off, as rekordbox does (see the module's header). The files
/// written are added to `rewritten`, with where the old ones were copied. Returns false when
/// the playlist is not there any more.
#[allow(clippy::too_many_arguments)]
fn write_artwork(tx: &Connection, files: &Files, id: &str, jpeg: Option<&[u8]>, rewritten: &mut Vec<(PathBuf, PathBuf)>, rng: &mut Rng, now: &str, usn: &mut i64) -> Result<bool> {
    let uuid: Option<String> = tx.query_row("SELECT COALESCE(UUID, '') FROM djmdPlaylist WHERE ID = ?1 AND rb_local_deleted = 0", [id], |r| r.get(0)).optional()?;
    let Some(uuid) = uuid.filter(|u| u.len() == 36 && u.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')) else { return Ok(false) };
    let rel = format!("/PIONEER/Artwork/{}/{}/artwork.jpg", &uuid[..3], &uuid[3..]);
    let picture = files.share.join(&rel[1..]);
    if jpeg.is_some() {
        std::fs::create_dir_all(picture.parent().context("no folder for the picture")?)?;
    }
    for (suffix, size) in [("", None), ("_m", Some(240)), ("_s", Some(80))] {
        let path = picture.with_file_name(format!("artwork{suffix}.jpg"));
        let old = path.exists();
        // rekordbox makes the middle one for tracks only: renewed if it is there.
        if !old && (suffix == "_m" || jpeg.is_none()) {
            continue;
        }
        let copy = files.backup.join(format!("{rel}-{usn}{suffix}").trim_start_matches('/'));
        if old {
            std::fs::create_dir_all(copy.parent().unwrap_or(&files.backup))?;
            std::fs::copy(&path, &copy)?;
        }
        rewritten.push((path.clone(), copy));
        match (jpeg, size) {
            (Some(jpeg), None) => write_file(&path, jpeg)?,
            (Some(jpeg), Some(size)) => write_file(&path, &crate::artwork::boxed_jpeg(jpeg, size)?)?,
            (None, _) => std::fs::remove_file(&path)?,
        }
    }
    let mut bump = || {
        *usn += 1;
        *usn - 1
    };
    tx.execute("UPDATE djmdPlaylist SET ImagePath = ?1, rb_local_usn = ?2, updated_at = ?3 WHERE ID = ?4", params![if jpeg.is_some() { rel.as_str() } else { "" }, bump(), now, id])?;
    let row = format!("djmdPlaylist_{uuid}_{}", rel.replace('/', "%2F"));
    let Some(jpeg) = jpeg else {
        tx.execute("DELETE FROM imageFile WHERE ID = ?1 AND usn IS NULL", [&row])?;
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM imageFile WHERE ID = ?1 AND rb_local_deleted = 0)", [&row], |r| r.get(0))? {
            tx.execute("UPDATE imageFile SET rb_local_deleted = 1, rb_local_usn = ?1, updated_at = ?2 WHERE ID = ?3", params![bump(), now, row])?;
        }
        return Ok(true);
    };
    // The path on this computer the way rekordbox writes it for tracks' pictures.
    let known: Option<(String, String)> = tx
        .query_row("SELECT rb_local_path, Path FROM contentFile WHERE Path LIKE '/PIONEER/Artwork/%' AND length(rb_local_path) > length(Path) LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let local = match known {
        Some((full, path)) if full.ends_with(&path) => format!("{}{rel}", &full[..full.len() - path.len()]),
        _ => picture.to_string_lossy().into_owned(),
    };
    tx.execute(
        "INSERT INTO imageFile (ID, TableName, TargetUUID, TargetID, Path, Hash, Size, rb_local_path, rb_file_hash_dirty, rb_local_file_status, rb_in_progress,
             rb_process_type, rb_priority, rb_file_size_dirty, UUID, rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, usn, rb_local_usn, created_at, updated_at)
         VALUES (?1, 'djmdPlaylist', ?2, ?3, ?4, ?5, ?6, ?7, 0, 0, 0, 0, 50, 0, ?8, 0, 0, 0, 0, NULL, ?9, ?10, ?10)
         ON CONFLICT (ID) DO UPDATE SET Hash = excluded.Hash, Size = excluded.Size, rb_local_path = excluded.rb_local_path, rb_local_deleted = 0,
             rb_local_usn = excluded.rb_local_usn, updated_at = excluded.updated_at",
        params![row, uuid, id, rel, crate::artwork::md5_hex(jpeg), jpeg.len() as i64, local, rng.uuid4(), bump(), now],
    )?;
    Ok(true)
}

/// A path as rekordbox keeps it: `/` between folders, and accented letters in one piece
/// (macOS; NFC).
fn stored_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    #[cfg(target_os = "macos")]
    let s = objc2_foundation::NSString::from_str(&s).precomposedStringWithCanonicalMapping().to_string();
    #[cfg(windows)]
    let s = {
        let s = s.strip_prefix(r"\\?\UNC\").map(|r| format!(r"\\{r}")).unwrap_or_else(|| s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned());
        s.replace('\\', "/")
    };
    s.to_string()
}

/// `djmdContent.FileType`: as on drives, but for bare AAC and for Apple Lossless.
fn file_type(t: &crate::library::Track) -> u16 {
    use lofty::mp4::{Mp4Codec, Mp4File};
    let lossless = || {
        let mut f = std::fs::File::open(&t.path).ok()?;
        let f = <Mp4File as lofty::file::AudioFile>::read_from(&mut f, lofty::config::ParseOptions::new().read_tags(false)).ok()?;
        Some(lofty::file::AudioFile::properties(&f).codec() == Some(Mp4Codec::ALAC))
    };
    match crate::library::extension(&t.path).as_str() {
        "aac" => 2,
        "m4a" | "mp4" if lossless() == Some(true) => 6,
        _ => t.file_type_code(),
    }
}

/// The number the file system gives a file, by which rekordbox finds one that moved.
fn file_number(path: &Path) -> Option<String> {
    #[cfg(unix)]
    return std::fs::metadata(path).ok().map(|m| (std::os::unix::fs::MetadataExt::ino(&m) as i64).to_string());
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// Make rows for the tracks added here, empty but for the file's facts, and put their ids for
/// the [`NewTrack::key`]s in `wanted`. `base` gets them as empty tracks, so that everything
/// else about them is written as edits. One rekordbox has already keeps its row, and nothing
/// of ours is written to it but its places in playlists.
fn add_tracks(tx: &Connection, wanted: &mut Wanted, base: &mut Base, rng: &mut Rng, now: &str, usn: &mut i64) -> Result<Vec<LinkedTrack>> {
    let (library, device): (Option<String>, Option<String>) = tx.query_row("SELECT DBID, DeviceID FROM djmdProperty LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut linked = Vec::new();
    for n in &wanted.new_tracks {
        let (t, key) = (&n.track, NewTrack::key(n.track.id));
        let path = stored_path(&t.path);
        let there: Option<String> = tx
            .query_row("SELECT ID FROM djmdContent WHERE FolderPath IN (?1, ?2) AND rb_local_deleted = 0 LIMIT 1", params![path, t.path.to_string_lossy()], |r| r.get(0))
            .optional()?;
        if let Some(id) = there {
            for of in [&mut wanted.state, &mut *base] {
                for k in [&key, &id] {
                    of.tracks.remove(k);
                    of.cues.remove(k);
                    of.fields.remove(k);
                    of.track_tags.remove(k);
                }
            }
            wanted.track_tags.remove(&key);
            linked.push(LinkedTrack { id: t.id, content: id.clone(), made: false, seen: n.seen });
            ids.insert(key, id);
            continue;
        }
        let id = loop {
            let id = (rng.next() >> 36).max(1).to_string();
            let taken: i64 = tx.query_row("SELECT COUNT(*) FROM djmdContent WHERE ID = ?1", [&id], |r| r.get(0))?;
            if taken == 0 {
                break id;
            }
        };
        let name = path.rsplit('/').next().unwrap_or(&path);
        tx.execute(
            "INSERT INTO djmdContent (ID, MasterSongID, FolderPath, FileNameL, FileNameS, Title, BPM, Length, BitRate, BitDepth, SampleRate, FileSize, FileType,
                 ISRC, StockDate, DateCreated, MasterDBID, DeviceID, rb_file_id, UUID, rb_local_usn, created_at, updated_at,
                 Commnt, Rating, ColorID, DJPlayCount, ReleaseYear, TrackNo, DiscNo, HotCueAutoLoad, DeliveryControl, DeliveryComment, Subtitle, Lyricist, ReleaseDate,
                 OrgFolderPath, ModifiedByRBM, Reserved1, ExtInfo, SamplerTrackInfo, SamplerPlayOffset, SamplerGain, VideoAssociate, LyricStatus, ServiceID,
                 rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, usn)
             VALUES (?1, ?1, ?2, ?3, '', ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?19,
                 '', 0, '0', 0, 0, 0, 0, 'on', 'on', '', '', '', '', '', '', '', 'null', 0, 0, 0.0, '0', 0, 0, 0, 0, 0, 0, NULL)",
            params![
                id,
                path,
                name,
                t.display_title(),
                (f64::from(t.bpm) * 100.0).round() as i64,
                t.duration_s.max(0.0) as i64,
                t.bitrate,
                if t.bit_depth == 0 { 16 } else { t.bit_depth },
                t.sample_rate,
                t.file_size as i64,
                file_type(t),
                t.isrc,
                t.date_added,
                library,
                device,
                file_number(&t.path),
                rng.uuid4(),
                *usn,
                now
            ],
        )?;
        *usn += 1;
        base.tracks.insert(id.clone(), TrackFields::default());
        base.cues.insert(id.clone(), Vec::new());
        base.fields.insert(id.clone(), TagFields { hot_cue_auto_load: true, ..Default::default() });
        base.track_tags.insert(id.clone(), Vec::new());
        linked.push(LinkedTrack { id: t.id, content: id.clone(), made: true, seen: n.seen });
        ids.insert(key, id);
    }
    fn put<V>(map: &mut BTreeMap<String, V>, ids: &HashMap<String, String>) {
        for (key, id) in ids {
            if let Some(v) = map.remove(key) {
                map.insert(id.clone(), v);
            }
        }
    }
    put(&mut wanted.state.tracks, &ids);
    put(&mut wanted.state.cues, &ids);
    put(&mut wanted.state.fields, &ids);
    put(&mut wanted.track_tags, &ids);
    let real = |k: &String| ids.get(k).unwrap_or(k).clone();
    for tracks in wanted.state.playlists.values_mut().map(|n| &mut n.tracks).chain(wanted.new.iter_mut().map(|n| &mut n.tracks)) {
        for t in tracks {
            *t = real(t);
        }
    }
    wanted.state.matching = wanted.state.matching.take().map(|m| m.iter().map(|(a, b)| pair(&real(a), &real(b))).collect());
    Ok(linked)
}

/// Write an added track's analysis files and cover, and register them on its row. Returns its
/// grid as the files hold it.
fn write_track_files(tx: &Connection, files: &Files, n: &NewTrack, content: &str, rewritten: &mut Vec<(PathBuf, PathBuf)>, now: &str, usn: &mut i64) -> Result<Vec<crate::analysis::GridSection>> {
    let uuid: String = tx.query_row("SELECT UUID FROM djmdContent WHERE ID = ?1", [content], |r| r.get(0))?;
    let mut write = |rel: &str, bytes: &[u8]| -> Result<()> {
        let path = files.share.join(&rel[1..]);
        std::fs::create_dir_all(path.parent().context("no folder for the file")?)?;
        // Not there before: taken away again if the write fails.
        rewritten.push((path.clone(), files.backup.join(format!("{content}-new"))));
        write_file(&path, bytes)
    };
    let mut set = |column: &str, value: rusqlite::types::Value| -> Result<()> {
        *usn += 1;
        tx.execute(&format!("UPDATE djmdContent SET {column} = ?1, rb_local_usn = ?2, updated_at = ?3 WHERE ID = ?4"), params![value, *usn - 1, now, content])?;
        Ok(())
    };
    let mut grid = Vec::new();
    let analysis: Option<crate::analysis::Analysis> = std::fs::read(&n.analysis).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let Some(mut a) = analysis.filter(|a| !a.beats.is_empty()) {
        if a.timeline < crate::analysis::TIMELINE {
            a.move_to_timeline(crate::analysis::timeline_lead_s(&n.track.path));
        }
        let rel = format!("/PIONEER/USBANLZ/{}/{}/ANLZ0000", &uuid[..3], &uuid[3..]);
        let name = stored_path(&n.track.path);
        let path = format!("?/{}", name.rsplit('/').next().unwrap_or_default());
        let samples = crate::mp3::total_samples(&n.track.path).map_or(0, |l| l.vbr_samples as u32);
        write(&format!("{rel}.DAT"), &crate::anlz::build_dat(&path, &a, &[], samples))?;
        write(&format!("{rel}.EXT"), &crate::anlz::build_ext(&path, &a, &[]))?;
        if !a.three_band.is_empty() {
            write(&format!("{rel}.2EX"), &crate::anlz::build_2ex(&path, &a))?;
        }
        let dat = format!("{rel}.DAT");
        grid = crate::masterdb::grid(&files.share, &dat);
        set("AnalysisDataPath", dat.into())?;
        set("Analysed", 105.into())?;
        set("ContentLink", 0x2c_0600.into())?;
        set("AnalysisUpdated", "1".to_owned().into())?;
    }
    if let Some(cover) = crate::library::extract_artwork(&n.track.path).and_then(|b| crate::artwork::whole_jpeg(&b, 800).ok()) {
        let rel = format!("/PIONEER/Artwork/{}/{}/artwork", &uuid[..3], &uuid[3..]);
        write(&format!("{rel}.jpg"), &cover)?;
        write(&format!("{rel}_m.jpg"), &crate::artwork::boxed_jpeg(&cover, 240)?)?;
        write(&format!("{rel}_s.jpg"), &crate::artwork::boxed_jpeg(&cover, 80)?)?;
        set("ImagePath", format!("{rel}.jpg").into())?;
    }
    Ok(grid)
}

/// A live membership row: its id, the track's id, its `TrackNo`.
type Member = (String, String, i64);

/// The writes, in one transaction.
pub(crate) fn apply(conn: &mut Connection, wanted: &Wanted, base: &Base, files: Option<&Files>) -> Result<Written> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let now = stamp();
    let mut usn = next_usn(&tx)?;
    let first = usn;
    let mut rng = Rng::new();
    let mut rows = 0usize;
    let bump = |usn: &mut i64| {
        let u = *usn;
        *usn += 1;
        u
    };

    // Tracks added here.
    let (mut with_ids, mut with_new);
    let mut linked = Vec::new();
    let (wanted, base) = if wanted.new_tracks.is_empty() {
        (wanted, base)
    } else {
        (with_ids, with_new) = (wanted.clone(), base.clone());
        linked = add_tracks(&tx, &mut with_ids, &mut with_new, &mut rng, &now, &mut usn)?;
        rows += linked.iter().filter(|l| l.made).count();
        (&with_ids, &with_new)
    };

    // Tracks: rating, colour, comment changed here.
    let colors: HashMap<u8, String> = {
        let mut st = tx.prepare("SELECT ID, SortKey FROM djmdColor")?;
        let v: Vec<(String, i64)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        v.into_iter().filter_map(|(id, k)| u8::try_from(k).ok().map(|k| (k, id))).collect()
    };
    for (id, f) in &wanted.state.tracks {
        let Some(old) = base.tracks.get(id) else { continue };
        if old == f {
            continue;
        }
        if old.rating != f.rating {
            rows += tx.execute("UPDATE djmdContent SET Rating = ?1, rb_local_usn = ?2, updated_at = ?3 WHERE ID = ?4 AND rb_local_deleted = 0", params![f.rating, bump(&mut usn), now, id])?;
        }
        if old.color != f.color {
            let color = if f.color == 0 { "0".to_owned() } else { colors.get(&f.color).cloned().unwrap_or_else(|| f.color.to_string()) };
            rows += tx.execute("UPDATE djmdContent SET ColorID = ?1, rb_local_usn = ?2, updated_at = ?3 WHERE ID = ?4 AND rb_local_deleted = 0", params![color, bump(&mut usn), now, id])?;
        }
        if old.comment != f.comment {
            rows += tx.execute("UPDATE djmdContent SET Commnt = ?1, rb_local_usn = ?2, updated_at = ?3 WHERE ID = ?4 AND rb_local_deleted = 0", params![f.comment, bump(&mut usn), now, id])?;
        }
    }

    // Playlists deleted here: they and everything under them, with their memberships.
    let gone: Vec<&String> = base.playlists.keys().filter(|id| !wanted.state.playlists.contains_key(*id)).collect();
    for id in gone {
        let mut doomed = vec![id.clone()];
        let mut i = 0;
        while i < doomed.len() {
            let mut st = tx.prepare("SELECT ID FROM djmdPlaylist WHERE ParentID = ?1 AND rb_local_deleted = 0")?;
            let kids: Vec<String> = st.query_map([&doomed[i]], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            doomed.extend(kids);
            i += 1;
        }
        for d in &doomed {
            let u = bump(&mut usn);
            rows += tx.execute("UPDATE djmdSongPlaylist SET rb_local_deleted = 1, rb_local_usn = ?1, updated_at = ?2 WHERE PlaylistID = ?3 AND rb_local_deleted = 0", params![u, now, d])?;
            rows += tx.execute("UPDATE djmdPlaylist SET rb_local_deleted = 1, rb_local_usn = ?1, updated_at = ?2 WHERE ID = ?3 AND rb_local_deleted = 0", params![bump(&mut usn), now, d])?;
        }
    }

    // Playlists and folders made here, parents first.
    let mut made: HashMap<u32, String> = HashMap::new();
    let mut state = wanted.state.clone();
    // Not part of what is wanted: as agreed before, but for what is written below.
    state.grids = base.grids.clone();
    state.track_tags = base.track_tags.clone();
    state.absent = base.absent.clone();
    for n in &wanted.new {
        let parent = match &n.parent {
            Ok(p) => p.clone(),
            Err(local) => made.get(local).cloned().context("a new playlist's folder was not made")?,
        };
        let id = loop {
            let id = rng.numeric_id();
            let taken: i64 = tx.query_row("SELECT COUNT(*) FROM djmdPlaylist WHERE ID = ?1", [&id], |r| r.get(0))?;
            if taken == 0 {
                break id;
            }
        };
        let seq: i64 = tx.query_row("SELECT COALESCE(MAX(Seq), -1) + 1 FROM djmdPlaylist WHERE ParentID = ?1 AND rb_local_deleted = 0", [&parent], |r| r.get(0))?;
        rows += tx.execute(
            "INSERT INTO djmdPlaylist (ID, Seq, Name, ImagePath, Attribute, ParentID, SmartList, UUID,
                 rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, usn, rb_local_usn, created_at, updated_at)
             VALUES (?1, ?2, ?3, NULL, ?4, ?5, NULL, ?6, 0, 0, 0, 0, NULL, ?7, ?8, ?8)",
            params![id, seq, n.name, i64::from(n.folder), parent, rng.uuid4(), bump(&mut usn), now],
        )?;
        made.insert(n.id, id.clone());
        state.playlists.insert(id, Node { name: n.name.clone(), parent, folder: n.folder, index: n.index, tracks: n.tracks.clone() });
    }

    // Names, parents and order: per parent, the children rekordcraft knows take its order;
    // rekordbox's own (intelligent playlists, its system lists) keep their places.
    let mut by_parent: BTreeMap<&str, Vec<(&String, &Node)>> = BTreeMap::new();
    for (id, n) in &state.playlists {
        by_parent.entry(n.parent.as_str()).or_default().push((id, n));
    }
    let known: HashSet<&String> = state.playlists.keys().collect();
    for (parent, mut kids) in by_parent {
        kids.sort_by_key(|k| k.1.index);
        let mut st = tx.prepare("SELECT ID, Seq, Name, ParentID FROM djmdPlaylist WHERE ParentID = ?1 AND rb_local_deleted = 0 ORDER BY Seq, ID")?;
        let live: Vec<(String, i64, Option<String>, String)> = st.query_map([parent], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
        drop(st);
        // Slots: rekordbox's own children stay where they are, ours fill the rest in order.
        let mut slots: Vec<Option<String>> = live.iter().map(|l| (!known.contains(&l.0)).then(|| l.0.clone())).collect();
        let foreign = slots.iter().filter(|s| s.is_some()).count();
        slots.resize(foreign + kids.len(), None);
        let mut ours = kids.iter();
        let order: Vec<String> = slots.into_iter().map(|s| s.unwrap_or_else(|| ours.next().map(|k| k.0.clone()).unwrap_or_default())).collect();
        // Renumbered only when the order changed, from where rekordbox's numbering starts (0
        // or 1); otherwise only names and parents are set.
        let live_ids: Vec<&String> = live.iter().map(|l| &l.0).collect();
        let reorder = order.iter().collect::<Vec<_>>() != live_ids;
        let start = live.first().map_or(0, |l| l.1.clamp(0, 1));
        for (k, id) in order.iter().enumerate() {
            let seq = if reorder { start + k as i64 } else { live.iter().find(|l| &l.0 == id).map_or(start + k as i64, |l| l.1) };
            let cur: Option<(i64, Option<String>, String)> =
                tx.query_row("SELECT Seq, Name, ParentID FROM djmdPlaylist WHERE ID = ?1 AND rb_local_deleted = 0", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
            let Some((cur_seq, cur_name, cur_parent)) = cur else { continue };
            let name = state.playlists.get(id).map(|n| n.name.clone()).or(cur_name.clone()).unwrap_or_default();
            if cur_seq != seq || cur_parent != parent || cur_name.as_deref() != Some(name.as_str()) {
                rows += tx.execute(
                    "UPDATE djmdPlaylist SET Seq = ?1, Name = ?2, ParentID = ?3, rb_local_usn = ?4, updated_at = ?5 WHERE ID = ?6 AND rb_local_deleted = 0",
                    params![seq, name, parent, bump(&mut usn), now, id],
                )?;
            }
        }
    }

    // Tracks of playlists changed here (or new): rows kept where they can be, the rest
    // removed, new ones added, then numbered 1..N in order.
    for (id, n) in &state.playlists {
        if n.folder || base.playlists.get(id).is_some_and(|b| b.tracks == n.tracks) {
            continue;
        }
        let mut st = tx.prepare("SELECT ID, ContentID, TrackNo FROM djmdSongPlaylist WHERE PlaylistID = ?1 AND rb_local_deleted = 0 ORDER BY TrackNo")?;
        let live: Vec<Member> = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        drop(st);
        let absent = |r: &Member| base.absent.as_ref().is_some_and(|a| a.contains(&r.1));
        let mut free: Vec<Option<&Member>> = live.iter().map(|r| (!absent(r)).then_some(r)).collect();
        let mut plan: Vec<(Option<&Member>, &String)> = Vec::new();
        let mut wanted_tracks = Vec::new();
        for c in &n.tracks {
            if tx.query_row("SELECT EXISTS(SELECT 1 FROM djmdContent WHERE ID = ?1 AND rb_local_deleted = 0)", [c], |r| r.get::<_, bool>(0))? {
                wanted_tracks.push(c);
            }
        }
        for c in wanted_tracks {
            let hit = free.iter_mut().find(|r| r.is_some_and(|r| &r.1 == c)).and_then(Option::take);
            plan.push((hit, c));
        }
        // Tracks that are not here keep their place: behind the track they stood behind.
        for (i, r) in live.iter().enumerate().filter(|(_, r)| absent(r)) {
            let before = live[..i].iter().rev().find_map(|b| plan.iter().position(|(row, _)| row.is_some_and(|row| row.0 == b.0)));
            plan.insert(before.map_or(0, |k| k + 1), (Some(r), &r.1));
        }
        for r in free.into_iter().flatten() {
            rows += tx.execute("UPDATE djmdSongPlaylist SET rb_local_deleted = 1, rb_local_usn = ?1, updated_at = ?2 WHERE ID = ?3", params![bump(&mut usn), now, r.0])?;
        }
        for (i, (row, content)) in plan.into_iter().enumerate() {
            let no = i as i64 + 1;
            match row {
                Some(r) if r.2 == no => {}
                Some(r) => rows += tx.execute("UPDATE djmdSongPlaylist SET TrackNo = ?1, rb_local_usn = ?2, updated_at = ?3 WHERE ID = ?4", params![no, bump(&mut usn), now, r.0])?,
                None => {
                    rows += tx.execute(
                        "INSERT INTO djmdSongPlaylist (ID, PlaylistID, ContentID, TrackNo, UUID,
                             rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, usn, rb_local_usn, created_at, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, 0, 0, 0, 0, NULL, ?6, ?7, ?7)",
                        params![rng.uuid4(), id, content, no, rng.uuid4(), bump(&mut usn), now],
                    )?;
                }
            }
        }
    }

    // Cues of tracks changed here: a cue whose slot, start and end are unchanged keeps its row
    // (and its colour), its name and Active Loop mark set; the rest are deleted or added.
    for (content, keys) in &state.cues {
        if base.cues.get(content).is_none_or(|b| b == keys) {
            continue;
        }
        let Some(content_uuid): Option<Option<String>> = tx.query_row("SELECT UUID FROM djmdContent WHERE ID = ?1 AND rb_local_deleted = 0", [content], |r| r.get(0)).optional()? else { continue };
        let mut st = tx.prepare("SELECT ID, Kind, InMsec, OutMsec, COALESCE(Comment, ''), Color, ColorTableIndex FROM djmdCue WHERE ContentID = ?1 AND rb_local_deleted = 0")?;
        let live: Vec<(String, i64, i64, Option<i64>, String, u8)> = st.query_map([content], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, cue_color(r.get(1)?, r.get(5)?, r.get(6)?))))?.collect::<rusqlite::Result<_>>()?;
        drop(st);
        let mut free: Vec<bool> = vec![true; live.len()];
        let mut add: Vec<&CueKey> = Vec::new();
        for k in keys {
            let kind = cue_kind(k);
            let end = k.end_ms.map(i64::from);
            let hit = live.iter().enumerate().position(|(i, l)| {
                let memory = l.1 == 0 || l.1 == 4;
                free[i] && (if k.hot == 0 { memory } else { l.1 == kind }) && l.2 == i64::from(k.start_ms) && l.3.filter(|o| *o > l.2) == end
            });
            match hit {
                Some(i) => {
                    free[i] = false;
                    let l = &live[i];
                    if l.1 != kind || l.4 != k.comment {
                        rows += tx.execute("UPDATE djmdCue SET Kind = ?1, Comment = ?2, rb_local_usn = ?3, updated_at = ?4 WHERE ID = ?5", params![kind, k.comment, bump(&mut usn), now, l.0])?;
                    }
                    if l.5 != k.color {
                        let (column, value) = if k.hot == 0 { ("Color", memory_color(k.color)) } else { ("ColorTableIndex", i64::from(k.color)) };
                        rows += tx.execute(&format!("UPDATE djmdCue SET {column} = ?1, rb_local_usn = ?2, updated_at = ?3 WHERE ID = ?4"), params![value, bump(&mut usn), now, l.0])?;
                    }
                }
                None => add.push(k),
            }
        }
        for (i, l) in live.iter().enumerate() {
            if free[i] {
                rows += tx.execute("UPDATE djmdCue SET rb_local_deleted = 1, rb_local_usn = ?1, updated_at = ?2 WHERE ID = ?3", params![bump(&mut usn), now, l.0])?;
            }
        }
        for k in add {
            let id = loop {
                let id = rng.numeric_id();
                let taken: i64 = tx.query_row("SELECT COUNT(*) FROM djmdCue WHERE ID = ?1", [&id], |r| r.get(0))?;
                if taken == 0 {
                    break id;
                }
            };
            let start = i64::from(k.start_ms);
            let (out_ms, out_frame) = match k.end_ms {
                Some(e) => (i64::from(e), i64::from(e) * 150 / 1000),
                None => (-1, 0),
            };
            rows += tx.execute(
                "INSERT INTO djmdCue (ID, ContentID, InMsec, InFrame, InMpegFrame, InMpegAbs, OutMsec, OutFrame, OutMpegFrame, OutMpegAbs,
                     Kind, Color, ColorTableIndex, ActiveLoop, Comment, BeatLoopSize, CueMicrosec, InPointSeekInfo, OutPointSeekInfo,
                     ContentUUID, UUID, rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, usn, rb_local_usn, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 0, 0, ?5, ?6, 0, 0, ?7, ?8, ?14, 0, ?9, 0, 0, NULL, NULL, ?10, ?11, 0, 0, 0, 0, NULL, ?12, ?13, ?13)",
                params![id, content, start, start * 150 / 1000, out_ms, out_frame, cue_kind(k), if k.hot == 0 { memory_color(k.color) } else { -1 }, k.comment, content_uuid, rng.uuid4(), bump(&mut usn), now, if k.hot == 0 { 0 } else { k.color }],
            )?;
        }
    }

    // Tags of tracks changed here.
    for (content, f) in &state.fields {
        let Some(old) = base.fields.get(content) else { continue };
        if old == f {
            continue;
        }
        let set = |column: &str, value: rusqlite::types::Value, usn: &mut i64| -> Result<usize> {
            Ok(tx.execute(&format!("UPDATE djmdContent SET {column} = ?1, rb_local_usn = ?2, updated_at = ?3 WHERE ID = ?4 AND rb_local_deleted = 0"), params![value, bump(usn), now, content])?)
        };
        use rusqlite::types::Value;
        if old.title != f.title {
            rows += set("Title", Value::Text(f.title.clone()), &mut usn)?;
        }
        if old.year != f.year {
            rows += set("ReleaseYear", Value::Integer(i64::from(f.year)), &mut usn)?;
        }
        if old.track_number != f.track_number {
            rows += set("TrackNo", Value::Integer(i64::from(f.track_number)), &mut usn)?;
        }
        if old.disc_number != f.disc_number {
            rows += set("DiscNo", Value::Integer(i64::from(f.disc_number)), &mut usn)?;
        }
        for (column, table, was, now_v) in [
            ("ArtistID", "djmdArtist", &old.artist, &f.artist),
            ("OrgArtistID", "djmdArtist", &old.original_artist, &f.original_artist),
            ("GenreID", "djmdGenre", &old.genre, &f.genre),
            ("LabelID", "djmdLabel", &old.label, &f.label),
            ("RemixerID", "djmdArtist", &old.remixer, &f.remixer),
            ("ComposerID", "djmdArtist", &old.composer, &f.composer),
        ] {
            if was != now_v {
                let id = intern(&tx, table, "Name", now_v.trim(), None, &mut rng, &now, &mut usn, |_| true)?;
                rows += set(column, Value::Text(id), &mut usn)?;
            }
        }
        if old.album != f.album || old.album_artist != f.album_artist {
            let artist = intern(&tx, "djmdArtist", "Name", &f.album_artist, None, &mut rng, &now, &mut usn, |_| true)?;
            let album = intern(&tx, "djmdAlbum", "Name", &f.album, Some(&artist), &mut rng, &now, &mut usn, |_| true)?;
            rows += set("AlbumID", Value::Text(album), &mut usn)?;
        }
        if old.lyricist != f.lyricist {
            rows += set("Lyricist", Value::Text(f.lyricist.clone()), &mut usn)?;
        }
        if old.release_date != f.release_date {
            rows += set("ReleaseDate", Value::Text(f.release_date.clone()), &mut usn)?;
        }
        if old.dj_play_count != f.dj_play_count {
            rows += set("DJPlayCount", Value::Integer(f.dj_play_count.into()), &mut usn)?;
        }
        if old.hot_cue_auto_load != f.hot_cue_auto_load {
            rows += set("HotCueAutoLoad", Value::Text(if f.hot_cue_auto_load { "on" } else { "off" }.into()), &mut usn)?;
        }
        if old.key != f.key {
            let id = intern(&tx, "djmdKey", "ScaleName", f.key.trim(), None, &mut rng, &now, &mut usn, |name| crate::key::classic(name) == f.key)?;
            rows += set("KeyID", Value::Text(id), &mut usn)?;
        }
    }

    // My Tag categories renamed here.
    for (id, name) in &state.categories {
        if base.categories.get(id).is_some_and(|b| b != name) {
            rows += tx.execute("UPDATE djmdMyTag SET Name = ?1, rb_local_usn = ?2, updated_at = ?3 WHERE ID = ?4 AND rb_local_deleted = 0", params![name, bump(&mut usn), now, id])?;
        }
    }
    // My Tags deleted here, with their tracks' rows.
    for id in base.my_tags.keys().filter(|id| !state.my_tags.contains_key(*id)) {
        rows += tx.execute("UPDATE djmdSongMyTag SET rb_local_deleted = 1, rb_local_usn = ?1, updated_at = ?2 WHERE MyTagID = ?3 AND rb_local_deleted = 0", params![bump(&mut usn), now, id])?;
        rows += tx.execute("UPDATE djmdMyTag SET rb_local_deleted = 1, rb_local_usn = ?1, updated_at = ?2 WHERE ID = ?3 AND rb_local_deleted = 0", params![bump(&mut usn), now, id])?;
    }
    // My Tags made here.
    let mut made_tags: HashMap<u32, String> = HashMap::new();
    for (local, cat, name, index) in &wanted.new_tags {
        let id = loop {
            let v = (rng.next() >> 32) as u32;
            if v < 5 || v == u32::MAX {
                continue;
            }
            let id = v.to_string();
            let taken: i64 = tx.query_row("SELECT COUNT(*) FROM djmdMyTag WHERE ID = ?1", [&id], |r| r.get(0))?;
            if taken == 0 {
                break id;
            }
        };
        rows += tx.execute(
            "INSERT INTO djmdMyTag (ID, Seq, Name, Attribute, ParentID, UUID,
                 rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, usn, rb_local_usn, created_at, updated_at)
             VALUES (?1, ?2, ?3, 0, ?4, ?5, 0, 0, 0, 0, NULL, ?6, ?7, ?7)",
            params![id, *index as i64 + 1, name, cat, rng.uuid4(), bump(&mut usn), now],
        )?;
        state.my_tags.insert(id.clone(), TagNode { category: cat.clone(), name: name.clone(), index: *index });
        made_tags.insert(*local, id);
    }
    // My Tags renamed, moved or reordered here: name, category and Seq (from 1).
    for (id, t) in &state.my_tags {
        if base.my_tags.get(id) == Some(t) || made_tags.values().any(|m| m == id) {
            continue;
        }
        rows += tx.execute(
            "UPDATE djmdMyTag SET Name = ?1, ParentID = ?2, Seq = ?3, rb_local_usn = ?4, updated_at = ?5 WHERE ID = ?6 AND rb_local_deleted = 0",
            params![t.name, t.category, t.index as i64 + 1, bump(&mut usn), now, id],
        )?;
    }
    // Each track's My Tags.
    for (content, tags) in &wanted.track_tags {
        let mut want: Vec<String> = tags.iter().filter_map(|t| match t {
            Ok(rb) => Some(rb.clone()),
            Err(local) => made_tags.get(local).cloned(),
        }).collect();
        want.sort();
        want.dedup();
        let Some(was) = base.track_tags.get(content) else { continue };
        if *was == want {
            continue;
        }
        let mut st = tx.prepare("SELECT MyTagID FROM djmdSongMyTag WHERE ContentID = ?1 AND rb_local_deleted = 0")?;
        let live: Vec<String> = st.query_map([content], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        drop(st);
        for gone in live.iter().filter(|t| !want.contains(t)) {
            rows += tx.execute("UPDATE djmdSongMyTag SET rb_local_deleted = 1, rb_local_usn = ?1, updated_at = ?2 WHERE ContentID = ?3 AND MyTagID = ?4 AND rb_local_deleted = 0", params![bump(&mut usn), now, content, gone])?;
        }
        for tag in want.iter().filter(|t| !live.contains(t)) {
            let no: i64 = tx.query_row("SELECT COALESCE(MAX(TrackNo), 0) + 1 FROM djmdSongMyTag WHERE MyTagID = ?1 AND rb_local_deleted = 0", [tag], |r| r.get(0))?;
            rows += tx.execute(
                "INSERT INTO djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, UUID,
                     rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, usn, rb_local_usn, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 0, 0, 0, 0, NULL, ?6, ?7, ?7)",
                params![rng.uuid4(), tag, content, no, rng.uuid4(), bump(&mut usn), now],
            )?;
        }
        state.track_tags.insert(content.clone(), want);
    }

    // Good matches made or taken off here.
    let (on, off) = wanted.matching_changes(base);
    for (a, b) in &off {
        rows += tx.execute(
            "UPDATE djmdRecommendLike SET rb_local_deleted = 1, rb_local_usn = ?1, updated_at = ?2
             WHERE rb_local_deleted = 0 AND (ContentID1 = ?3 AND ContentID2 = ?4 OR ContentID1 = ?4 AND ContentID2 = ?3)",
            params![bump(&mut usn), now, a, b],
        )?;
    }
    for (a, b) in &on {
        let missing: bool = tx.query_row(
            "SELECT (SELECT COUNT(*) FROM djmdContent WHERE ID IN (?1, ?2) AND rb_local_deleted = 0) = 2
                 AND NOT EXISTS (SELECT 1 FROM djmdRecommendLike WHERE rb_local_deleted = 0 AND (ContentID1 = ?1 AND ContentID2 = ?2 OR ContentID1 = ?2 AND ContentID2 = ?1))",
            params![a, b],
            |r| r.get(0),
        )?;
        if missing {
            let made = chrono::Utc::now().timestamp_millis();
            rows += tx.execute(
                "INSERT INTO djmdRecommendLike (ID, ContentID1, ContentID2, LikeRate, DataCreatedH, DataCreatedL, UUID,
                     rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, usn, rb_local_usn, created_at, updated_at)
                 VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6, 0, 0, 0, 0, NULL, ?7, ?8, ?8)",
                params![rng.uuid4(), a, b, made >> 32, made & 0xffff_ffff, rng.uuid4(), bump(&mut usn), now],
            )?;
        }
    }
    let mut matching = base.matching.clone().unwrap_or_default();
    matching.retain(|p| !off.contains(p));
    matching.extend(on);
    state.matching = Some(matching);

    // Beat grids edited here: the analysis files first (copied aside, then rewritten), then the
    // row; a failure puts the files back.
    let mut grids = Vec::new();
    let mut rewritten: Vec<(PathBuf, PathBuf)> = Vec::new();
    let result = (|| -> Result<()> {
        let Some(files) = files else { return Ok(()) };
        for (content, beats) in &wanted.grids {
            let row: Option<(String, Option<String>)> =
                tx.query_row("SELECT COALESCE(AnalysisDataPath, ''), AnalysisUpdated FROM djmdContent WHERE ID = ?1 AND rb_local_deleted = 0", [content], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
            let Some((rel, updated)) = row else { continue };
            let rel = rel.trim_start_matches(['/', '\\']);
            if rel.is_empty() || rel.split(['/', '\\']).any(|p| p == "..") {
                continue;
            }
            let dat = files.share.join(rel);
            let Ok(old) = std::fs::read(&dat) else { continue };
            let new = crate::anlz::with_beat_grid(&old, beats).context("not an analysis file")?;
            let ext = dat.with_extension("EXT");
            let new_ext = std::fs::read(&ext).ok().and_then(|b| crate::anlz::without_extended_grid(&b));
            for (path, bytes) in [(Some(&dat), Some(new)), (new_ext.as_ref().map(|_| &ext), new_ext.clone())] {
                let (Some(path), Some(bytes)) = (path, bytes) else { continue };
                let copy = files.backup.join(path.strip_prefix(&files.share).unwrap_or(path));
                if !copy.exists() {
                    std::fs::create_dir_all(copy.parent().unwrap_or(&files.backup))?;
                    std::fs::copy(path, &copy)?;
                }
                rewritten.push((path.clone(), copy));
                write_file(path, &bytes)?;
            }
            // rekordbox's modifyAnalysisUpdated: the first UTF-16 unit, moved on by one.
            let unit = updated.as_deref().unwrap_or("").encode_utf16().next().unwrap_or(0).wrapping_add(1);
            let updated = if unit == 0 { String::new() } else { String::from_utf16_lossy(&[unit]) };
            let bpm = beats.first().map_or(0, |b| i64::from(b.tempo));
            rows += tx.execute("UPDATE djmdContent SET BPM = ?1, AnalysisUpdated = ?2, rb_local_usn = ?3, updated_at = ?4 WHERE ID = ?5", params![bpm, updated, bump(&mut usn), now, content])?;
            let secs = crate::analysis::Analysis { beats: beats.clone(), ..Default::default() }.sections();
            state.grids.insert(content.clone(), secs.clone());
            grids.push((content.clone(), secs));
        }
        for (n, l) in wanted.new_tracks.iter().zip(&linked).filter(|(_, l)| l.made) {
            let secs = write_track_files(&tx, files, n, &l.content, &mut rewritten, &now, &mut usn)?;
            if !secs.is_empty() {
                state.grids.insert(l.content.clone(), secs.clone());
                grids.push((l.content.clone(), secs));
            }
        }
        Ok(())
    })();
    let result = result.and_then(|()| {
        let Some(files) = files else { return Ok(Vec::new()) };
        let mut done = Vec::new();
        for (local, id, jpeg) in &wanted.artwork {
            let Some(id) = id.as_ref().or_else(|| made.get(local)) else { continue };
            if write_artwork(&tx, files, id, jpeg.as_deref(), &mut rewritten, &mut rng, &now, &mut usn)? {
                rows += 2;
                done.push((*local, jpeg.as_deref().map(crate::artwork::md5_hex)));
            }
        }
        Ok(done)
    });
    // A file without a copy was not there before.
    let restore = |rewritten: &[(PathBuf, PathBuf)]| {
        for (path, copy) in rewritten {
            let _ = if copy.exists() { std::fs::copy(copy, path).map(|_| ()) } else { std::fs::remove_file(path) };
        }
    };
    if let Err(e) = &result {
        let e = anyhow::anyhow!("{e:#}");
        restore(&rewritten);
        return Err(e);
    }
    let artwork = result.unwrap_or_default();

    if usn > first {
        let set = tx.execute("UPDATE agentRegistry SET int_1 = ?1, updated_at = ?2 WHERE registry_id = 'localUpdateCount'", params![usn - 1, now]);
        if !matches!(set, Ok(1)) {
            restore(&rewritten);
            set?;
            bail!("rekordbox's change counter is missing or doubled");
        }
    }
    if let Err(e) = tx.commit() {
        restore(&rewritten);
        return Err(e.into());
    }
    Ok(Written { created: made.into_iter().collect(), base: state, rows, backup: None, grids, created_tags: made_tags.into_iter().collect(), artwork, read_again: linked.iter().any(|l| !l.made), tracks: linked })
}

impl Library {
    /// After a [`write`]: the playlists made in rekordbox are linked to theirs, and what both
    /// now agree on is kept, grids written included.
    pub fn rekordbox_written(&mut self, w: &Written) {
        for l in &w.tracks {
            if let Some(t) = self.track_mut(l.id) {
                t.rekordbox_id = Some(l.content.clone());
                if l.made {
                    t.hot_cue_auto_load = true;
                    self.rekordbox_made.insert(l.content.clone());
                    self.rekordbox_grid_seen.insert(l.id, l.seen);
                }
            }
        }
        for (id, rb) in &w.created {
            if let Some(p) = self.playlist_mut(*id) {
                p.rekordbox_id = Some(rb.clone());
            }
        }
        for (id, hash) in &w.artwork {
            // Another picture may have been chosen while this one was written.
            let present = std::fs::read(self.playlist_artwork_path(*id)).ok().map(|b| crate::artwork::md5_hex(&b));
            if let Some(p) = self.playlist_mut(*id) {
                p.rekordbox_artwork = hash.clone();
                p.artwork_edited = present != *hash;
            }
        }
        for (id, rb) in &w.created_tags {
            if let Some(t) = self.my_tags.iter_mut().flat_map(|c| c.tags.iter_mut()).find(|t| t.id == *id) {
                t.rekordbox_id = Some(rb.clone());
            }
        }
        for (content, secs) in &w.grids {
            if let Some(id) = self.tracks.iter().find(|t| t.rekordbox_id.as_deref() == Some(content)).map(|t| t.id) {
                self.rekordbox_grids.insert(id, crate::rbxml::grid_hash(secs));
            }
        }
        self.rekordbox_base = Some(w.base.clone());
    }

    /// Whether what the two last agreed on predates the syncing of cues, grids or good matches,
    /// or lost the tracks' My Tags (a write used to drop them, and the grids), or does not say
    /// which of rekordbox's tracks are not here: rekordbox's library should be read again before
    /// anything is written.
    pub fn rekordbox_base_stale(&self) -> bool {
        self.rekordbox_base.as_ref().is_some_and(|b| {
            let before_cues = b.cues.is_empty() && b.grids.is_empty();
            let before_tags = b.fields.is_empty() || !b.information_fields || b.track_tags.is_empty();
            !b.tracks.is_empty() && (before_cues || before_tags || b.matching.is_none() || b.absent.is_none())
        })
    }

    /// What rekordbox should get from this library, when anything differs from what the two
    /// last agreed on; `None` before the first read of rekordbox's library.
    pub fn rekordbox_changes(&mut self) -> Option<Wanted> {
        if self.rekordbox_base_stale() {
            return None;
        }
        let grids = self.rekordbox_grid_edits();
        let base = self.rekordbox_base.as_ref()?;
        let mut w = wanted(self);
        w.grids = grids;
        w.differs(base).then_some(w)
    }

    /// Beat grids edited here since the two last agreed: a linked track whose analysis file
    /// changed and whose grid now differs from rekordbox's. A file seen for the first time is
    /// only noted (an analysis made here takes rekordbox's grid, not the other way round).
    fn rekordbox_grid_edits(&mut self) -> Vec<(String, Vec<crate::analysis::Beat>)> {
        let mut out = Vec::new();
        let Some(base) = self.rekordbox_base.as_ref() else { return out };
        let linked: Vec<(u32, String)> = self.tracks.iter().filter_map(|t| t.rekordbox_id.clone().map(|rb| (t.id, rb))).collect();
        let mut seen = std::mem::take(&mut self.rekordbox_grid_seen);
        for (id, rb) in linked {
            let Some(mtime) = modified_ms(&self.analysis_path(id)) else { continue };
            match seen.insert(id, mtime) {
                Some(old) if old != mtime => {}
                _ => continue,
            }
            let Some(a) = self.load_analysis(id) else { continue };
            if let Some(theirs) = base.grids.get(&rb) {
                if !a.beats.is_empty() && !same_grid(theirs, &a.sections()) {
                    out.push((rb, a.beats.clone()));
                }
            }
        }
        self.rekordbox_grid_seen = seen;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// rekordbox's tables with the columns the reader and the writer use.
    fn fixture(dir: &Path) -> Connection {
        let c = Connection::open(dir.join("master.db")).unwrap();
        c.pragma_update(None, "key", "secret").unwrap();
        let sync = "UUID, rb_data_status, rb_local_data_status, rb_local_deleted DEFAULT 0, rb_local_synced, usn, rb_local_usn, created_at, updated_at";
        c.execute_batch(&format!(
            "create table agentRegistry (registry_id, int_1, created_at, updated_at);
             insert into agentRegistry values ('localUpdateCount', 40, '', '');
             create table djmdContent (ID, FolderPath, Title, ArtistID, AlbumID, GenreID, LabelID, RemixerID, ComposerID, Commnt, KeyID,
                 ReleaseYear, TrackNo, DiscNo, BPM, Length, Rating, ColorID, StockDate, AnalysisDataPath, AnalysisUpdated, ReleaseDate, OrgArtistID, Lyricist, Subtitle, DeliveryComment, DJPlayCount, HotCueAutoLoad, DeliveryControl, DateCreated,
                 FileNameL, FileNameS, BitRate, BitDepth, SampleRate, FileSize, FileType, ISRC, MasterDBID, MasterSongID, DeviceID, rb_file_id, OrgFolderPath, ModifiedByRBM,
                 Reserved1, ExtInfo, SamplerTrackInfo, SamplerPlayOffset, SamplerGain, VideoAssociate, LyricStatus, ServiceID, Analysed, ContentLink, ImagePath, {sync});
             create table djmdProperty (DBID, DeviceID);
             insert into djmdProperty values ('777', 'device');
             create table djmdArtist (ID, Name, {sync}); create table djmdAlbum (ID, Name, AlbumArtistID, {sync}); create table djmdGenre (ID, Name, {sync});
             create table djmdLabel (ID, Name, {sync}); create table djmdKey (ID, ScaleName, {sync}); create table djmdColor (ID, SortKey);
             create table djmdMyTag (ID, Seq, Name, Attribute, ParentID, {sync});
             create table djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, {sync});
             create table djmdRecommendLike (ID primary key, ContentID1, ContentID2, LikeRate, DataCreatedH, DataCreatedL, {sync});
             insert into djmdColor values ('1', 1), ('2', 2), ('3', 3);
             create table djmdCue (ID, ContentID, InMsec, InFrame, InMpegFrame, InMpegAbs, OutMsec, OutFrame, OutMpegFrame, OutMpegAbs,
                 Kind, Color, ColorTableIndex, ActiveLoop, Comment, BeatLoopSize, CueMicrosec, InPointSeekInfo, OutPointSeekInfo, ContentUUID, {sync});
             create table djmdPlaylist (ID, Seq, Name, ImagePath, Attribute, ParentID, SmartList, {sync});
             create table djmdSongPlaylist (ID, PlaylistID, ContentID, TrackNo, {sync});
             create table contentFile (ID, Path, rb_local_path);
             insert into contentFile values ('t', '/PIONEER/Artwork/0/artwork.jpg', '/somewhere/share/PIONEER/Artwork/0/artwork.jpg');
             create table imageFile (ID primary key, TableName, TargetUUID, TargetID, Path, Hash, Size, rb_local_path, rb_insync_hash, rb_insync_local_usn,
                 rb_file_hash_dirty, rb_local_file_status, rb_in_progress, rb_process_type, rb_temp_path, rb_priority, rb_file_size_dirty, {sync});"
        ))
        .unwrap();
        for (id, path, usn) in [("1", dir.join("a.mp3"), 41), ("2", dir.join("b.mp3"), 42)] {
            std::fs::write(&path, b"").unwrap();
            c.execute(
                "insert into djmdContent (ID, FolderPath, Title, Rating, ColorID, Commnt, StockDate, AnalysisDataPath, AnalysisUpdated, BPM, UUID, rb_local_deleted, rb_local_usn)
                 values (?1, ?2, ?1, 0, '0', '', '2024-02-23', '', '1', 12000, 'uuid-' || ?1, 0, ?3)",
                params![id, path.to_string_lossy(), usn],
            )
            .unwrap();
        }
        c.execute_batch(
            "insert into djmdPlaylist (ID, Seq, Name, Attribute, ParentID, rb_local_deleted) values
                 ('p1', 1, 'First', 0, 'root', 0), ('f', 2, 'Folder', 1, 'root', 0), ('p2', 1, 'Inner', 0, 'f', 0),
                 ('s', 3, 'Smart', 4, 'root', 0);
             insert into djmdSongPlaylist (ID, PlaylistID, ContentID, TrackNo, rb_local_deleted) values
                 ('m1', 'p1', '1', 1, 0), ('m2', 'p1', '2', 2, 0), ('m3', 'p2', '1', 1, 0);",
        )
        .unwrap();
        c
    }

    fn read(c: &Connection, dir: &Path) -> RbCollection {
        crate::masterdb::read_conn(c, dir).unwrap().0
    }

    fn names(lib: &Library, parent: u32) -> Vec<String> {
        lib.children(parent).iter().map(|p| p.name.clone()).collect()
    }

    #[test]
    fn a_track_removed_here_comes_back_with_rekordboxs_data() {
        let dir = tempfile::tempdir().unwrap();
        let c = fixture(dir.path());
        c.execute_batch(
            "update djmdContent set Rating = 5, Title = 'Good title', ColorID = '2', Commnt = 'Peak' where ID = '1';
             insert into djmdCue (ID, ContentID, InMsec, OutMsec, Kind, ActiveLoop, Comment, rb_local_deleted) values ('q', '1', 1000, -1, 1, 0, 'Drop', 0);
             insert into djmdMyTag (ID, Seq, Name, Attribute, ParentID, rb_local_deleted) values ('1', 1, 'Genre', 1, 'root', 0), ('100', 1, 'Techno', 0, '1', 0);
             insert into djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, rb_local_deleted) values ('s', '100', '1', 1, 0);",
        )
        .unwrap();
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        let mine = |lib: &Library| lib.tracks.iter().find(|x| x.rekordbox_id.as_deref() == Some("1")).unwrap().clone();
        let before = mine(&lib);
        assert_eq!((before.rating, before.color, before.cues.len(), before.tags.len()), (5, 2, 1, 1));
        lib.remove_tracks(&HashSet::from([before.id]));
        lib.sync_rekordbox(&read(&c, dir.path()));
        let after = mine(&lib);
        assert_ne!(after.id, before.id);
        assert_eq!(TrackFields { rating: after.rating, color: after.color, comment: after.comment.clone() }, TrackFields { rating: 5, color: 2, comment: "Peak".into() });
        assert_eq!((TagFields::of_track(&after), cue_keys(&after.cues), &after.tags), (TagFields::of_track(&before), cue_keys(&before.cues), &before.tags));
        // Nothing of the track goes back to rekordbox.
        let (w, base) = (wanted(&lib), lib.rekordbox_base.as_ref().unwrap());
        assert_eq!((w.state.tracks.get("1"), w.state.cues.get("1"), w.state.fields.get("1")), (base.tracks.get("1"), base.cues.get("1"), base.fields.get("1")));
        assert_eq!(sorted_ok(&w.track_tags["1"]), base.track_tags["1"]);
    }

    #[test]
    fn a_track_whose_file_moved_stays_the_same_track() {
        let dir = tempfile::tempdir().unwrap();
        let c = fixture(dir.path());
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        let t = lib.tracks.iter().find(|t| t.rekordbox_id.as_deref() == Some("1")).unwrap().clone();
        let count = lib.tracks.len();
        let list = |lib: &Library| lib.playlists.iter().filter(|p| p.track_ids.contains(&t.id)).map(|p| p.id).collect::<Vec<_>>();
        let lists = list(&lib);
        assert!(!lists.is_empty());
        // Found again here; rekordbox still has the old place, and changed the playlists.
        let moved = t.path.with_file_name("moved.mp3");
        std::fs::rename(&t.path, &moved).unwrap();
        lib.set_track_file(t.id, &moved).unwrap();
        lib.rekordbox_base.as_mut().unwrap().playlists.values_mut().for_each(|n| n.tracks.clear());
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert_eq!((lib.track(t.id).map(|t| t.path.clone()), lib.tracks.len(), list(&lib)), (Some(moved.canonicalize().unwrap()), count, lists.clone()));
        // Found again in rekordbox, gone here.
        let there = t.path.with_file_name("there.mp3");
        std::fs::rename(&moved, &there).unwrap();
        c.execute("update djmdContent set FolderPath = ?1 where ID = '1'", [there.to_string_lossy()]).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert_eq!((lib.track(t.id).map(|t| t.path.clone()), lib.tracks.len(), list(&lib)), (Some(there.canonicalize().unwrap()), count, lists));
    }

    #[test]
    fn edits_here_go_to_rekordbox_and_both_sides_merge() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert!(lib.rekordbox_changes().is_none(), "nothing to write right after a read");
        let a = lib.tracks.iter().find(|t| t.title == "1").unwrap().id;
        let b = lib.tracks.iter().find(|t| t.title == "2").unwrap().id;

        // Edited here: a rating and colour, a rename, two tracks swapped, a folder deleted, a
        // playlist made with a track.
        let t = lib.track_mut(a).unwrap();
        t.rating = 4;
        t.color = 3;
        let first = lib.children(0)[0].id;
        lib.playlist_mut(first).unwrap().name = "First renamed".into();
        lib.playlist_mut(first).unwrap().track_ids = vec![b, a];
        let folder = lib.children(0)[1].id;
        lib.delete_node(folder);
        let new = lib.new_node("Made here", 0, false);
        lib.playlist_mut(new).unwrap().track_ids = vec![b];

        let w = lib.rekordbox_changes().expect("there is something to write");
        let written = apply(&mut c, &w, lib.rekordbox_base.as_ref().unwrap(), None).unwrap();
        lib.rekordbox_written(&written);
        assert!(lib.rekordbox_changes().is_none(), "nothing left to write");

        // rekordbox's library now holds it, with rekordbox's bookkeeping.
        let (rating, color, usn): (i64, String, i64) = c.query_row("select Rating, ColorID, rb_local_usn from djmdContent where ID = '1'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert_eq!((rating, color.as_str()), (4, "3"));
        assert!(usn > 42);
        let counter: i64 = c.query_row("select int_1 from agentRegistry", [], |r| r.get(0)).unwrap();
        let top: i64 = c.query_row("select max(rb_local_usn) from (select rb_local_usn from djmdContent union all select rb_local_usn from djmdPlaylist union all select rb_local_usn from djmdSongPlaylist)", [], |r| r.get(0)).unwrap();
        assert_eq!(counter, top, "the counter is the last change number used");
        let deleted: Vec<String> = {
            let mut st = c.prepare("select ID from djmdPlaylist where rb_local_deleted = 1 order by ID").unwrap();
            st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
        };
        assert_eq!(deleted, ["f", "p2"], "the folder and what is in it, kept as deleted rows");
        let m3: i64 = c.query_row("select rb_local_deleted from djmdSongPlaylist where ID = 'm3'", [], |r| r.get(0)).unwrap();
        assert_eq!(m3, 1);
        let (new_id, stamp, status): (String, String, i64) =
            c.query_row("select ID, created_at, rb_data_status from djmdPlaylist where Name = 'Made here'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert!(new_id.parse::<u64>().is_ok() && stamp.ends_with("+00:00") && status == 0, "{new_id} {stamp}");

        let rb = read(&c, dir.path());
        let pl: Vec<(&str, Vec<String>)> = rb.playlists.iter().map(|n| (n.name.as_str(), n.keys.clone())).collect();
        assert_eq!(pl, [("Made here", vec!["2".to_string()]), ("First renamed", vec!["2".to_string(), "1".to_string()])], "the Smart list keeps its place, unread");
        let seqs: Vec<(String, i64)> = {
            let mut st = c.prepare("select Name, Seq from djmdPlaylist where ParentID = 'root' and rb_local_deleted = 0 order by Seq").unwrap();
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
        };
        assert_eq!(seqs.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["Made here", "Smart", "First renamed"], "rekordbox's own list keeps its place; the new one is on top");

        // Reading back changes nothing here.
        lib.sync_rekordbox(&rb);
        assert_eq!(names(&lib, 0), ["Made here", "First renamed"]);
        assert!(lib.rekordbox_changes().is_none());

        // Both sides change: rekordbox renames, this library rates. Each keeps the other's.
        c.execute("update djmdPlaylist set Name = 'Renamed in rekordbox' where ID = 'p1'", []).unwrap();
        lib.track_mut(b).unwrap().rating = 2;
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert_eq!(names(&lib, 0), ["Made here", "Renamed in rekordbox"]);
        assert_eq!(lib.track(b).unwrap().rating, 2, "the rating made here stays");
        let w = lib.rekordbox_changes().unwrap();
        assert_eq!(w.state.tracks["2"].rating, 2);
        // And when both change the same thing, rekordbox's wins.
        lib.track_mut(a).unwrap().comment = "here".into();
        c.execute("update djmdContent set Commnt = 'there' where ID = '1'", []).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert_eq!(lib.track(a).unwrap().comment, "there");
    }

    fn picture(shade: u8) -> Vec<u8> {
        let mut b = Vec::new();
        image::RgbImage::from_pixel(300, 200, image::Rgb([shade; 3])).write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Jpeg).unwrap();
        b
    }

    fn shade(path: &Path) -> Option<u8> {
        image::open(path).ok().map(|i| i.to_rgb8()).map(|i| i.get_pixel(i.width() / 2, i.height() / 2)[0])
    }

    #[test]
    fn our_cue_analysis_playlist_is_not_added_to_rekordboxs() {
        use crate::library::CUE_PLAYLIST;
        let dir = tempfile::tempdir().unwrap();
        let mut lib = Library::open(dir.path()).unwrap();
        lib.create_playlist("Set");
        let ours = lib.create_playlist(CUE_PLAYLIST);
        assert_eq!(lib.cue_playlist(), Some(ours));
        assert_eq!(wanted(&lib).new.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["Set"]);
        // rekordbox's own, whatever it is called, comes before it.
        let theirs = lib.create_playlist("CUE");
        lib.playlist_mut(theirs).unwrap().rekordbox_id = Some("200000".into());
        assert_eq!(lib.cue_playlist(), Some(theirs));
        assert!(wanted(&lib).state.playlists.contains_key("200000"));
    }

    #[test]
    fn a_playlists_picture_follows_rekordbox_until_changed_here() {
        let dir = tempfile::tempdir().unwrap();
        let c = fixture(dir.path());
        // rekordbox keeps the path when it changes the picture.
        let file = dir.path().join("PIONEER/Artwork/a/artwork.jpg");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, picture(0)).unwrap();
        c.execute("update djmdPlaylist set ImagePath = '/PIONEER/Artwork/a/artwork.jpg' where ID = 'p1'", []).unwrap();
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        let id = lib.playlists.iter().find(|p| p.name == "First").unwrap().id;
        let here = lib.playlist_artwork_path(id);
        assert_eq!(shade(&here), Some(0));
        assert!(lib.rekordbox_changes().is_none());

        lib.set_playlist_artwork(id, Some(&picture(100))).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert_eq!(shade(&here), Some(100), "the one chosen here stays");
        assert!(lib.rekordbox_changes().is_some());
        std::fs::rename(&file, file.with_extension("away")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert_eq!(shade(&here), Some(100), "a missing file changes nothing");
        std::fs::write(&file, picture(200)).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert_eq!(shade(&here), Some(200), "changed in rekordbox");
        assert!(lib.rekordbox_changes().is_none(), "rekordbox's wins");
        c.execute("update djmdPlaylist set ImagePath = null where ID = 'p1'", []).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert_eq!(shade(&here), None, "deleted in rekordbox");

        lib.set_playlist_artwork(id, Some(&picture(100))).unwrap();
        lib.delete_node(id);
        assert!(!here.exists());
    }

    #[test]
    fn a_playlists_picture_goes_to_rekordbox() {
        const UUID: &str = "0123abcd-1111-4222-8333-444455556666";
        const PATH: &str = "/PIONEER/Artwork/012/3abcd-1111-4222-8333-444455556666/artwork.jpg";
        let dir = tempfile::tempdir().unwrap();
        let share = dir.path().join("share");
        let mut c = fixture(dir.path());
        c.execute("update djmdPlaylist set UUID = ?1 where ID = 'p1'", [UUID]).unwrap();
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, &share));
        let files = Files { share: share.clone(), backup: dir.path().join("backup") };
        let id = lib.playlists.iter().find(|p| p.name == "First").unwrap().id;
        let new = lib.create_playlist("Made here");
        lib.set_playlist_artwork(id, Some(&picture(100))).unwrap();
        lib.set_playlist_artwork(new, Some(&picture(50))).unwrap();

        // A write that fails leaves no file behind.
        c.execute_batch("create trigger stop before update on agentRegistry begin select raise(abort, 'no'); end;").unwrap();
        let w = lib.rekordbox_changes().unwrap();
        assert!(apply(&mut c, &w, lib.rekordbox_base.as_ref().unwrap(), Some(&files)).is_err());
        assert!(!share.join(&PATH[1..]).exists());
        c.execute_batch("drop trigger stop").unwrap();

        let written = apply(&mut c, &w, lib.rekordbox_base.as_ref().unwrap(), Some(&files)).unwrap();
        lib.rekordbox_written(&written);
        assert!(lib.rekordbox_changes().is_none());
        let row: (String, String, String, String, i64, String, i64) = c
            .query_row("select ID, TargetUUID, Path, Hash, Size, rb_local_path, rb_priority from imageFile where TargetID = 'p1'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
            })
            .unwrap();
        // As rekordbox 7 names it for a playlist of this UUID.
        assert_eq!(row.0, format!("djmdPlaylist_{UUID}_%2FPIONEER%2FArtwork%2F012%2F3abcd-1111-4222-8333-444455556666%2Fartwork.jpg"));
        assert_eq!((row.1.as_str(), row.2.as_str(), row.6), (UUID, PATH, 50));
        assert_eq!((row.3, row.4), (crate::artwork::md5_hex(&picture(100)), picture(100).len() as i64));
        assert_eq!(row.5, format!("/somewhere/share{PATH}"));
        assert_eq!(shade(&share.join(&PATH[1..])), Some(100));
        assert_eq!(shade(&share.join(&PATH[1..]).with_file_name("artwork_s.jpg")), Some(100));
        assert_eq!(c.query_row("select count(*) from djmdPlaylist p join imageFile i on i.Path = p.ImagePath and i.TargetUUID = p.UUID", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
        let (count, top): (i64, i64) =
            c.query_row("select int_1, (select max(rb_local_usn) from imageFile) from agentRegistry", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(count, top);

        // Read back it is the same picture; a second one takes the same row and files.
        lib.sync_rekordbox(&read(&c, &share));
        assert!(lib.rekordbox_changes().is_none());
        lib.set_playlist_artwork(id, Some(&picture(200))).unwrap();
        let w = lib.rekordbox_changes().unwrap();
        lib.rekordbox_written(&apply(&mut c, &w, lib.rekordbox_base.as_ref().unwrap(), Some(&files)).unwrap());
        assert_eq!(c.query_row("select count(*) from imageFile", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
        assert_eq!(shade(&share.join(&PATH[1..])), Some(200));

        // Taken off: as rekordbox 7 leaves it. When that fails, the files are back.
        lib.set_playlist_artwork(id, None).unwrap();
        lib.sync_rekordbox(&read(&c, &share));
        assert_eq!(shade(&lib.playlist_artwork_path(id)), None, "rekordbox's does not come back");
        let w = lib.rekordbox_changes().unwrap();
        c.execute_batch("create trigger stop before update on agentRegistry begin select raise(abort, 'no'); end;").unwrap();
        assert!(apply(&mut c, &w, lib.rekordbox_base.as_ref().unwrap(), Some(&files)).is_err());
        assert_eq!(shade(&share.join(&PATH[1..])), Some(200));
        c.execute_batch("drop trigger stop").unwrap();
        let before: i64 = c.query_row("select int_1 from agentRegistry", [], |r| r.get(0)).unwrap();
        lib.rekordbox_written(&apply(&mut c, &w, lib.rekordbox_base.as_ref().unwrap(), Some(&files)).unwrap());
        assert_eq!(c.query_row("select ImagePath from djmdPlaylist where ID = 'p1'", [], |r| r.get::<_, String>(0)).unwrap(), "");
        assert_eq!(c.query_row("select count(*) from imageFile where TargetID = 'p1'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(c.query_row("select int_1 from agentRegistry", [], |r| r.get::<_, i64>(0)).unwrap(), before + 1);
        assert_eq!(std::fs::read_dir(share.join(&PATH[1..]).parent().unwrap()).unwrap().count(), 0);
        lib.sync_rekordbox(&read(&c, &share));
        assert!(lib.rekordbox_changes().is_none());

        // One chosen and taken off again before it was written: nothing to write.
        lib.set_playlist_artwork(id, Some(&picture(9))).unwrap();
        lib.set_playlist_artwork(id, None).unwrap();
        assert!(lib.rekordbox_changes().is_none());
    }

    #[test]
    fn cues_and_grids_go_to_rekordbox() {
        use crate::anlz::Cue;
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        // Track 1 has rekordbox's analysis files (a 120 BPM grid) and two cues; hot cue A has a
        // colour of its own.
        let rel = "/PIONEER/USBANLZ/ab/cd/ANLZ0000.DAT";
        let dat = dir.path().join(&rel[1..]);
        std::fs::create_dir_all(dat.parent().unwrap()).unwrap();
        let mut a = crate::analysis::Analysis { duration_s: 60.0, bpm: 120.0, ..Default::default() };
        a.regrid(0.0, 120.0);
        std::fs::write(&dat, crate::anlz::build_dat("/a.mp3", &a, &[], 0)).unwrap();
        std::fs::write(dat.with_extension("EXT"), crate::anlz::build_ext("/a.mp3", &a, &[])).unwrap();
        c.execute("update djmdContent set AnalysisDataPath = ?1 where ID = '1'", [rel]).unwrap();
        c.execute_batch(
            "insert into djmdCue (ID, ContentID, InMsec, OutMsec, Kind, Color, ColorTableIndex, Comment, ContentUUID, rb_local_deleted) values
                 ('c1', '1', 1000, -1, 0, 255, 0, 'intro', 'uuid-1', 0), ('c2', '1', 2000, -1, 1, -1, 7, '', 'uuid-1', 0);",
        )
        .unwrap();

        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        let a_id = lib.tracks.iter().find(|t| t.title == "1").unwrap().id;
        assert_eq!(lib.track(a_id).unwrap().cues.len(), 2);
        // rekordcraft's own analysis of the track, with rekordbox's grid; seen once.
        let mut mine = crate::analysis::Analysis { duration_s: 60.0, bpm: 120.0, ..Default::default() };
        mine.regrid(0.0, 120.0);
        lib.store_analysis(a_id, &mine).unwrap();
        assert!(lib.rekordbox_changes().is_none(), "an analysis seen for the first time is not an edit");

        // Edited here: the memory cue renamed, hot cue B and an Active Loop added; the grid
        // moved to 125 BPM.
        std::thread::sleep(std::time::Duration::from_millis(20));
        mine.regrid(0.0, 125.0);
        lib.store_analysis(a_id, &mine).unwrap();
        let t = lib.track_mut(a_id).unwrap();
        t.cues.iter_mut().find(|c| c.hot_cue == 0).unwrap().comment = "drop".into();
        assert_eq!((t.cues[0].color, t.cues[1].color), (0, 7), "hot cue A's colour came over");
        t.cues.push(Cue { color: 42, ..Cue::point(2, 3000) });
        t.cues.push(Cue { hot_cue: 0, time_ms: 5000, loop_end_ms: Some(6000), comment: String::new(), active_loop: true, color: 0 });

        let w = lib.rekordbox_changes().expect("cues and a grid to write");
        assert_eq!(w.grids.len(), 1);
        let files = Files { share: dir.path().to_path_buf(), backup: dir.path().join("bk") };
        let written = apply(&mut c, &w, lib.rekordbox_base.as_ref().unwrap(), Some(&files)).unwrap();
        lib.rekordbox_written(&written);

        type Row = (String, i64, i64, i64, i64, i64, i64, String, String);
        let rows: Vec<Row> = {
            let mut st = c
                .prepare("select ID, Kind, InMsec, coalesce(InFrame, 0), OutMsec, coalesce(OutFrame, 0), Color * 1000 + ColorTableIndex, Comment, ContentUUID from djmdCue where rb_local_deleted = 0 order by InMsec")
                .unwrap();
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?))).unwrap().map(Result::unwrap).collect()
        };
        assert_eq!((rows[0].0.as_str(), rows[0].7.as_str()), ("c1", "drop"), "the memory cue keeps its row, renamed");
        assert_eq!((rows[1].0.as_str(), rows[1].6), ("c2", -1000 + 7), "hot cue A keeps its row and colour");
        let b = &rows[2];
        assert_eq!((b.1, b.2, b.3, b.4, b.5, b.6, b.8.as_str()), (2, 3000, 450, -1, 0, -1000 + 42, "uuid-1"), "hot cue B as rekordbox writes one");
        let l = &rows[3];
        assert_eq!((l.1, l.2, l.4, l.5, l.6), (4, 5000, 6000, 900, 255_000), "the Active Loop is kind 4");

        // The grid: the .DAT's PQTZ, the row's BPM and AnalysisUpdated; the old file kept aside.
        let (beats, _) = crate::anlz::read_device(&std::fs::read(&dat).unwrap(), &std::fs::read(dat.with_extension("EXT")).unwrap(), &[]);
        assert_eq!(beats.beats[0].tempo, 12500);
        let (bpm, updated): (i64, String) = c.query_row("select BPM, AnalysisUpdated from djmdContent where ID = '1'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((bpm, updated.as_str()), (12500, "2"));
        assert!(dir.path().join("bk").join(&rel[1..]).is_file(), "the .DAT was copied aside first");

        // Read back: nothing left to write, and the cues and grid stay as made here.
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert!(lib.rekordbox_changes().is_none());
        assert_eq!(lib.track(a_id).unwrap().cues.len(), 4);

        // Colours changed here, and one taken off, go to the same rows.
        for c in &mut lib.track_mut(a_id).unwrap().cues {
            c.color = match (c.hot_cue, c.time_ms) {
                (0, 1000) => 7,
                (1, _) => 0,
                _ => c.color,
            };
        }
        let w = lib.rekordbox_changes().expect("colours to write");
        let written = apply(&mut c, &w, lib.rekordbox_base.as_ref().unwrap(), Some(&files)).unwrap();
        lib.rekordbox_written(&written);
        let colors = |id: &str| c.query_row("select Color, ColorTableIndex from djmdCue where ID = ?1 and rb_local_deleted = 0", [id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).unwrap();
        assert_eq!((colors("c1"), colors("c2")), ((6, 0), (-1, 0)));
        // And changed in rekordbox, they come here.
        c.execute("update djmdCue set Color = 255 where ID = 'c1'", []).unwrap();
        c.execute("update djmdCue set ColorTableIndex = 9 where ID = 'c2'", []).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert!(lib.rekordbox_changes().is_none());
        let color = |hot, at| lib.track(a_id).unwrap().cues.iter().find(|c| (c.hot_cue, c.time_ms) == (hot, at)).unwrap().color;
        assert_eq!((color(0, 1000), color(1, 2000), color(2, 3000)), (0, 9, 42));
    }

    #[test]
    fn upgrading_the_snapshot_does_not_push_embedded_tags_or_drop_pending_edits() {
        let dir = tempfile::tempdir().unwrap();
        let c = fixture(dir.path());
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        lib.rekordbox_base.as_mut().unwrap().information_fields = false;
        let t = lib.tracks.iter_mut().find(|t| t.rekordbox_id.as_deref() == Some("1")).unwrap();
        t.title = "Local edit".into();
        t.album_artist = "From file".into();
        assert!(lib.rekordbox_changes().is_none());
        c.execute("update djmdContent set DJPlayCount=3 where ID='1'", []).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        let changes = lib.rekordbox_changes().expect("pending title");
        let fields = &changes.state.fields["1"];
        assert_eq!((fields.title.as_str(), fields.album_artist.as_str(), fields.dj_play_count), ("Local edit", "", 3));
    }

    #[test]
    fn information_fields_round_trip_without_changing_shared_albums() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        c.execute_batch(
            "insert into djmdArtist (ID, Name) values ('a', 'Band');
             insert into djmdAlbum (ID, Name, AlbumArtistID) values ('al', 'Record', 'a');
             update djmdContent set AlbumID='al', OrgArtistID='a', Lyricist='Writer', ReleaseDate='2020-01-02',
                 Subtitle='Mix', DJPlayCount=3, HotCueAutoLoad='on', DeliveryControl='off', DeliveryComment='Note', DateCreated='2019-01-02';",
        ).unwrap();
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        let t = lib.tracks.iter_mut().find(|t| t.rekordbox_id.as_deref() == Some("1")).unwrap();
        assert_eq!(t.album_artist, "Band");
        let fields = serde_json::to_value(&*t).unwrap();
        for (key, value) in [("original_artist","Band"), ("lyricist","Writer"), ("release_date","2020-01-02"),
            ("mix_name","Mix"), ("message","Note"), ("date_created","2019-01-02")] {
            assert_eq!(fields[key], value);
        }
        assert_eq!(fields["dj_play_count"], 3);
        assert_eq!(fields["hot_cue_auto_load"], true);
        assert_eq!(fields["publish_track_info"], false);
        t.album_artist = "Other".into();
        t.original_artist.clear();
        t.lyricist = "New writer".into();
        t.release_date.clear();
        t.dj_play_count = 7;
        t.hot_cue_auto_load = false;
        t.track_number = 9;
        t.disc_number = 2;
        let changes = lib.rekordbox_changes().unwrap();
        let written = apply(&mut c, &changes, lib.rekordbox_base.as_ref().unwrap(), None).unwrap();
        lib.rekordbox_written(&written);
        let rb = read(&c, dir.path());
        let first = rb.tracks.iter().find(|t| t.id == "1").unwrap();
        assert_eq!((first.lyricist.as_str(), first.release_date.as_str()), ("New writer", ""));
        assert_eq!((first.dj_play_count, first.hot_cue_auto_load, first.track_number, first.disc_number), (7, false, 9, 2));
        assert_eq!((first.message.as_str(), first.mix_name.as_str(), first.publish_track_info), ("Note", "Mix", false));
        lib.sync_rekordbox(&rb);
        for t in &lib.tracks {
            let first = t.rekordbox_id.as_deref() == Some("1");
            assert_eq!(t.album_artist, if first { "Other" } else { "Band" });
            assert_eq!(t.original_artist, if first { "" } else { "Band" });
        }
        assert!(lib.rekordbox_changes().is_none());
    }

    #[test]
    fn tags_and_my_tags_go_to_rekordbox() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        c.execute_batch(
            "insert into djmdArtist (ID, Name, rb_local_deleted) values ('a1', 'Old Artist', 0);
             insert into djmdKey (ID, ScaleName, rb_local_deleted) values ('k1', '8A', 0);
             update djmdContent set ArtistID = 'a1', KeyID = 'k1', ReleaseYear = 2020 where ID = '1';
             insert into djmdMyTag (ID, Seq, Name, Attribute, ParentID, rb_local_deleted) values
                 ('1', 1, 'Genre', 1, 'root', 0), ('2', 2, 'Components', 1, 'root', 0), ('3', 3, 'Situation', 1, 'root', 0), ('4', 4, 'Untitled Column', 1, 'root', 0),
                 ('100', 1, 'Acid House', 0, '1', 0), ('101', 2, 'Deep House', 0, '1', 0), ('200', 1, 'Synth', 0, '2', 0);
             insert into djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, rb_local_deleted) values ('s1', '100', '1', 1, 0);",
        )
        .unwrap();
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert!(lib.rekordbox_changes().is_none(), "nothing to write after reading");
        let a = lib.tracks.iter().find(|t| t.rekordbox_id.as_deref() == Some("1")).unwrap().id;
        assert_eq!((lib.track(a).unwrap().artist.as_str(), lib.track(a).unwrap().key.as_str()), ("Old Artist", "Am"));
        let acid = lib.my_tags[0].tags.iter().find(|t| t.name == "Acid House").unwrap().id;
        assert_eq!(lib.track(a).unwrap().tags, vec![acid], "the track's My Tag, by rekordbox's id");
        assert!(lib.my_tags[0].tags.iter().all(|t| t.rekordbox_id.is_some() || !["Acid House", "Deep House"].contains(&t.name.as_str())), "rekordbox's tags linked by name, no duplicates");

        // Edited here: title, a new artist, the key, a category renamed, Deep House put on the
        // track, a new tag made and put on it, Synth deleted.
        let deep = lib.my_tags[0].tags.iter().find(|t| t.name == "Deep House").unwrap().id;
        let synth = lib.my_tags[1].tags.iter().find(|t| t.name == "Synth").unwrap().id;
        let t = lib.track_mut(a).unwrap();
        t.title = "New title".into();
        t.artist = "New Artist".into();
        t.key = "C".into();
        lib.my_tags[2].name = "Floor".into();
        let cat = lib.my_tags[0].id;
        let mine = lib.add_tag(cat, "Minimal");
        lib.set_tag(&[a], deep, true);
        lib.set_tag(&[a], mine, true);
        lib.delete_tag(synth);

        let w = lib.rekordbox_changes().expect("tags to write");
        let written = apply(&mut c, &w, lib.rekordbox_base.as_ref().unwrap(), None).unwrap();
        lib.rekordbox_written(&written);
        assert!(lib.rekordbox_changes().is_none(), "nothing left to write");

        let one = |sql: &str| -> String { c.query_row(sql, [], |r| r.get::<_, Option<String>>(0)).unwrap().unwrap_or_default() };
        assert_eq!(one("select Title from djmdContent where ID = '1'"), "New title");
        assert_eq!(one("select a.Name from djmdContent c join djmdArtist a on a.ID = c.ArtistID where c.ID = '1'"), "New Artist", "a new artist row");
        assert_eq!(one("select k.ScaleName from djmdContent c join djmdKey k on k.ID = c.KeyID where c.ID = '1'"), "C");
        assert_eq!(one("select Name from djmdMyTag where ID = '3'"), "Floor");
        let synth_gone: i64 = c.query_row("select rb_local_deleted from djmdMyTag where ID = '200'", [], |r| r.get(0)).unwrap();
        assert_eq!(synth_gone, 1, "Synth deleted, as rekordbox deletes");
        let minimal: (String, i64, String) = c.query_row("select ID, Seq, ParentID from djmdMyTag where Name = 'Minimal'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert!(minimal.0.parse::<u32>().unwrap() >= 5 && minimal.2 == "1", "{minimal:?}");
        let mut on: Vec<String> = {
            let mut st = c.prepare("select t.Name from djmdSongMyTag s join djmdMyTag t on t.ID = s.MyTagID where s.ContentID = '1' and s.rb_local_deleted = 0").unwrap();
            st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
        };
        on.sort();
        assert_eq!(on, ["Acid House", "Deep House", "Minimal"]);

        // Both sides: rekordbox renames a tag, this library changes the year. Both kept.
        c.execute("update djmdMyTag set Name = 'Acid' where ID = '100'", []).unwrap();
        lib.track_mut(a).unwrap().year = 2024;
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert_eq!(lib.tag_name(acid), Some("Acid"));
        assert_eq!(lib.track(a).unwrap().year, 2024, "the year made here stays");
        assert_eq!(lib.rekordbox_changes().unwrap().state.fields["1"].year, 2024);
    }

    #[test]
    fn edits_after_a_write_still_go_to_rekordbox() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        c.execute_batch(
            "insert into djmdMyTag (ID, Seq, Name, Attribute, ParentID, rb_local_deleted) values ('1', 1, 'Genre', 1, 'root', 0), ('100', 1, 'Techno', 0, '1', 0), ('101', 2, 'House', 0, '1', 0);
             insert into djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, rb_local_deleted) values ('s', '100', '1', 1, 0);",
        )
        .unwrap();
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        let grid = vec![crate::analysis::GridSection { start_ms: 10.0, bpm: 120.0, number: 1 }];
        lib.rekordbox_base.as_mut().unwrap().grids.insert("1".into(), grid.clone());
        let id = lib.tracks.iter().find(|t| t.rekordbox_id.as_deref() == Some("1")).unwrap().id;
        let house = lib.my_tags.iter().flat_map(|c| &c.tags).find(|t| t.name == "House").unwrap().id;
        // Something else is written first.
        lib.track_mut(id).unwrap().rating = 3;
        let write = |lib: &mut Library, c: &mut Connection| {
            let w = lib.rekordbox_changes().expect("there is something to write");
            let written = apply(c, &w, lib.rekordbox_base.as_ref().unwrap(), None).unwrap();
            lib.rekordbox_written(&written);
        };
        write(&mut lib, &mut c);
        let base = lib.rekordbox_base.as_ref().unwrap();
        assert_eq!(base.grids.get("1"), Some(&grid), "an edited grid is told by the one agreed on");
        assert_eq!(base.track_tags.get("1"), Some(&vec!["100".to_owned()]));
        lib.track_mut(id).unwrap().tags.push(house);
        write(&mut lib, &mut c);
        assert_eq!(read(&c, dir.path()).tracks.iter().find(|t| t.id == "1").unwrap().my_tags.len(), 2);

        // A base that lost them (written before this was mended): read again, and tags given
        // here in the meantime stay.
        c.execute("update djmdSongMyTag set rb_local_deleted = 1 where MyTagID = '101'", []).unwrap();
        lib.rekordbox_base.as_mut().unwrap().track_tags.clear();
        assert!(lib.rekordbox_base_stale());
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert!(!lib.rekordbox_base_stale());
        assert_eq!(lib.track(id).unwrap().tags.len(), 2);
        assert!(lib.rekordbox_changes().is_some());
    }

    #[test]
    fn a_track_whose_file_is_not_found_stays_in_rekordboxs_playlists() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        std::fs::write(dir.path().join("c.mp3"), b"").unwrap();
        // Track 3's file is on a drive that is not connected.
        for (id, path) in [("3", "/nowhere/x.mp3".to_owned()), ("4", dir.path().join("c.mp3").to_string_lossy().into_owned())] {
            c.execute("insert into djmdContent (ID, FolderPath, Title, Rating, ColorID, Commnt, UUID, rb_local_deleted) values (?1, ?2, ?1, 0, '0', '', '', 0)", [id, path.as_str()]).unwrap();
        }
        c.execute_batch(
            "delete from djmdSongPlaylist where PlaylistID = 'p1';
             insert into djmdSongPlaylist (ID, PlaylistID, ContentID, TrackNo, rb_local_deleted) values ('a', 'p1', '1', 1, 0), ('b', 'p1', '3', 2, 0), ('c', 'p1', '2', 3, 0);",
        )
        .unwrap();
        let members = |c: &Connection| -> Vec<(String, i64)> {
            let mut st = c.prepare("select ContentID, TrackNo from djmdSongPlaylist where PlaylistID = 'p1' and rb_local_deleted = 0 order by TrackNo").unwrap();
            let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
            v
        };
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert_eq!(lib.tracks.len(), 3);
        assert!(lib.rekordbox_changes().is_none(), "nothing was changed here");
        // The playlist is changed here: only what was changed changes there.
        let id = |rb: &str| lib.tracks.iter().find(|t| t.rekordbox_id.as_deref() == Some(rb)).unwrap().id;
        let (one, two, four) = (id("1"), id("2"), id("4"));
        let list = lib.playlists.iter().find(|p| p.rekordbox_id.as_deref() == Some("p1")).unwrap().id;
        let write = |lib: &mut Library, c: &mut Connection| {
            let w = lib.rekordbox_changes().expect("there is something to write");
            let written = apply(c, &w, lib.rekordbox_base.as_ref().unwrap(), None).unwrap();
            lib.rekordbox_written(&written);
            assert!(lib.rekordbox_changes().is_none());
        };
        lib.playlist_mut(list).unwrap().track_ids = vec![one, four, two];
        write(&mut lib, &mut c);
        let at = |v: &[(&str, i64)]| v.iter().map(|(a, b)| (a.to_string(), *b)).collect::<Vec<_>>();
        assert_eq!(members(&c), at(&[("1", 1), ("3", 2), ("4", 3), ("2", 4)]));
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert!(lib.rekordbox_changes().is_none());
        lib.playlist_mut(list).unwrap().track_ids = vec![two];
        write(&mut lib, &mut c);
        assert_eq!(members(&c), at(&[("3", 1), ("2", 2)]));
        // The drive is back: the track shows up in its place.
        std::fs::write(dir.path().join("x.mp3"), b"").unwrap();
        c.execute("update djmdContent set FolderPath = ?1 where ID = '3'", [dir.path().join("x.mp3").to_string_lossy()]).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert_eq!(lib.playlist_mut(list).unwrap().track_ids.len(), 2);
        assert!(lib.rekordbox_changes().is_none());
    }

    /// Eight seconds of clicks, two a second, as a WAV file.
    fn wav(path: &Path) {
        let mut b = Vec::new();
        let n = 44_100u32 * 8;
        b.extend(b"RIFF");
        b.extend((36 + n * 2).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend([1, 0, 1, 0]);
        b.extend(44_100u32.to_le_bytes());
        b.extend(88_200u32.to_le_bytes());
        b.extend([2, 0, 16, 0]);
        b.extend(b"data");
        b.extend((n * 2).to_le_bytes());
        for i in 0..n {
            let v = if i % 22_050 < 400 { if i % 40 < 20 { 20_000i16 } else { -20_000 } } else { 0 };
            b.extend(v.to_le_bytes());
        }
        std::fs::write(path, b).unwrap();
    }

    #[test]
    fn a_track_added_here_goes_to_rekordbox() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        c.execute_batch("insert into djmdMyTag (ID, Seq, Name, Attribute, ParentID, rb_local_deleted) values ('1', 1, 'Genre', 1, 'root', 0), ('100', 1, 'Techno', 0, '1', 0);").unwrap();
        let share = dir.path().join("share");
        let files = Files { share: share.clone(), backup: dir.path().join("backup") };
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        // On disk with the accent apart.
        let path = dir.path().join("Cafe\u{301}.wav");
        wav(&path);
        let id = lib.import_paths(std::slice::from_ref(&path))[0];
        assert!(lib.rekordbox_changes().is_none(), "it waits for its analysis");
        let mut a = crate::analysis::Analysis { bpm: 120.0, ..Default::default() };
        a.set_sections(&[crate::analysis::GridSection { start_ms: 100.0, bpm: 120.0, number: 2 }]);
        a.duration_s = 8.0;
        a.set_sections(&[crate::analysis::GridSection { start_ms: 100.0, bpm: 120.0, number: 2 }]);
        a.preview = vec![5; 400];
        a.detail = vec![5; 1200];
        lib.save_analysis_result(id, &mut a).unwrap();
        let techno = lib.my_tags.iter().flat_map(|c| &c.tags).find(|t| t.name == "Techno").unwrap().id;
        let other = lib.tracks.iter().find(|t| t.rekordbox_id.as_deref() == Some("2")).unwrap().id;
        let t = lib.track_mut(id).unwrap();
        (t.title, t.artist, t.key, t.rating, t.comment, t.tags) = ("Made".into(), "Someone".into(), "Am".into(), 4, "new".into(), vec![techno]);
        t.cues = vec![crate::anlz::Cue::point(1, 600)];
        lib.set_matched(id, other, true);
        let first = lib.playlists.iter().find(|p| p.rekordbox_id.as_deref() == Some("p1")).unwrap().id;
        lib.playlist_mut(first).unwrap().track_ids.insert(1, id);
        let own = lib.new_node("Own", 0, false);
        lib.playlist_mut(own).unwrap().track_ids = vec![id];
        let write = |lib: &mut Library, c: &mut Connection| {
            let w = lib.rekordbox_changes().expect("there is something to write");
            let written = apply(c, &w, lib.rekordbox_base.as_ref().unwrap(), Some(&files)).unwrap();
            lib.rekordbox_written(&written);
            assert!(written.read_again || lib.rekordbox_changes().is_none());
            written
        };
        assert!(!write(&mut lib, &mut c).read_again);

        let rb = lib.track(id).unwrap().rekordbox_id.clone().unwrap();
        assert!(rb.parse::<u32>().unwrap() < 1 << 28);
        let theirs = read(&c, &share);
        let x = theirs.tracks.iter().find(|t| t.id == rb).unwrap();
        assert!(x.location.to_string_lossy().ends_with("Caf\u{e9}.wav") || !cfg!(target_os = "macos"));
        assert_eq!((x.title.as_str(), x.artist.as_str(), x.key.as_str(), x.rating, x.comment.as_str(), x.my_tags.as_slice()), ("Made", "Someone", "Am", 4, "new", &["100".to_owned()][..]));
        assert_eq!((x.cues.len(), x.cues[0].time_ms, x.bpm, x.hot_cue_auto_load), (1, 600, 120.0, true));
        assert_eq!((x.grid.len(), x.grid[0].number, x.grid[0].start_ms.round()), (1, 2, 100.0));
        assert_eq!(theirs.matching, [pair(&rb, "2")]);
        let lists: Vec<Vec<String>> = theirs.playlists.iter().filter(|n| !n.folder).map(|n| n.keys.clone()).collect();
        assert_eq!(lists, [vec![rb.clone()], vec!["1".into(), rb.clone(), "2".into()]]);
        let row: (String, i64, i64, i64, String, String, i64, i64) = c
            .query_row("select FileNameL, FileType, SampleRate, Length, MasterDBID, DeviceID, Analysed, ContentLink from djmdContent where ID = ?1 and MasterSongID = ID", [&rb], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?))
            })
            .unwrap();
        assert_eq!((row.1, row.2, row.3, row.4.as_str(), row.5.as_str(), row.6, row.7), (11, 44_100, 8, "777", "device", 105, 0x2c_0600));
        let (counter, top): (i64, i64) = c.query_row("select int_1, (select max(rb_local_usn) from (select rb_local_usn from djmdContent union all select rb_local_usn from djmdSongPlaylist)) from agentRegistry", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert!(counter >= top);

        // Reading it back changes nothing on either side, and it is the same track.
        let count = lib.tracks.len();
        lib.sync_rekordbox(&theirs);
        assert_eq!((lib.tracks.len(), lib.track(id).unwrap().rekordbox_id.as_deref()), (count, Some(rb.as_str())));
        assert!(lib.rekordbox_changes().is_none());

        // Removed here: it stays in rekordbox, and does not come back by itself.
        lib.remove_tracks(&HashSet::from([id]));
        lib.sync_rekordbox(&read(&c, &share));
        assert_eq!(lib.tracks.len(), count - 1);
        assert!(lib.rekordbox_changes().is_none());
        // Added again: the same track of rekordbox, as it is there.
        c.execute("update djmdContent set Rating = 5 where ID = ?1", [&rb]).unwrap();
        let again = lib.import_paths(&[path])[0];
        lib.save_analysis_result(again, &mut a).unwrap();
        assert!(write(&mut lib, &mut c).read_again);
        lib.sync_rekordbox(&read(&c, &share));
        let t = lib.track(again).unwrap();
        assert_eq!((t.rekordbox_id.as_deref(), t.rating, t.title.as_str(), t.cues.len()), (Some(rb.as_str()), 5, "Made", 1));
        assert!(lib.rekordbox_changes().is_none());
        assert_eq!(c.query_row("select count(*) from djmdContent", [], |r| r.get::<_, i64>(0)).unwrap(), 3);
    }

    #[test]
    fn a_write_that_fails_leaves_no_files_of_a_new_track() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        let files = Files { share: dir.path().join("share"), backup: dir.path().join("backup") };
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        let path = dir.path().join("new.wav");
        wav(&path);
        let id = lib.import_paths(&[path])[0];
        let mut a = crate::analysis::Analysis { bpm: 120.0, duration_s: 8.0, ..Default::default() };
        a.set_sections(&[crate::analysis::GridSection { start_ms: 100.0, bpm: 120.0, number: 1 }]);
        lib.save_analysis_result(id, &mut a).unwrap();
        c.execute_batch("create trigger stop before update of int_1 on agentRegistry begin select raise(abort, 'no'); end;").unwrap();
        let w = lib.rekordbox_changes().unwrap();
        assert!(apply(&mut c, &w, lib.rekordbox_base.as_ref().unwrap(), Some(&files)).is_err());
        fn count(dir: &Path) -> usize {
            std::fs::read_dir(dir).map_or(0, |d| d.flatten().map(|e| if e.path().is_dir() { count(&e.path()) } else { 1 }).sum())
        }
        assert_eq!(count(&files.share), 0);
        assert_eq!(c.query_row("select count(*) from djmdContent", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
        assert!(lib.track(id).unwrap().rekordbox_id.is_none());
    }

    #[test]
    fn good_matches_go_both_ways() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        let [a, b] = ["1", "2"].map(|t| lib.tracks.iter().find(|x| x.title == t).unwrap().id);
        let live = |c: &Connection| c.query_row("select count(*) from djmdRecommendLike where rb_local_deleted = 0", [], |r| r.get::<_, i64>(0)).unwrap();
        let write = |c: &mut Connection, lib: &mut Library| {
            let w = lib.rekordbox_changes().expect("there is something to write");
            let written = apply(c, &w, lib.rekordbox_base.as_ref().unwrap(), None).unwrap();
            lib.rekordbox_written(&written);
            assert!(lib.rekordbox_changes().is_none(), "nothing left to write");
            written.rows
        };
        // Marked here: a row in rekordbox, its time in two halves.
        let before = chrono::Utc::now().timestamp_millis();
        assert!(lib.set_matched(b, a, true) && !lib.set_matched(a, b, true));
        assert_eq!(write(&mut c, &mut lib), 1);
        let (x, y, rate, high, low, usn): (String, String, Option<i64>, i64, i64, i64) = c
            .query_row("select ContentID1, ContentID2, LikeRate, DataCreatedH, DataCreatedL, rb_local_usn from djmdRecommendLike", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })
            .unwrap();
        assert_eq!((x.as_str(), y.as_str(), rate), ("1", "2", None));
        assert!((before..before + 60_000).contains(&(high << 32 | low)));
        assert_eq!(usn, c.query_row("select int_1 from agentRegistry", [], |r| r.get::<_, i64>(0)).unwrap());
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert!(lib.matched(a, b));
        // Taken off here.
        lib.set_matched(a, b, false);
        write(&mut c, &mut lib);
        assert_eq!(live(&c), 0);
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert!(!lib.matched(a, b));
        // Marked in rekordbox (the other way round), then taken off there.
        c.execute_batch("insert into djmdRecommendLike (ID, ContentID1, ContentID2, rb_local_deleted) values ('x', '2', '1', 0)").unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert!(lib.matched(a, b) && lib.rekordbox_changes().is_none());
        c.execute_batch("update djmdRecommendLike set rb_local_deleted = 1").unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert!(!lib.matched(a, b) && lib.rekordbox_changes().is_none());
        // Marked on both sides: one row.
        c.execute_batch("update djmdRecommendLike set rb_local_deleted = 0 where ID = 'x'").unwrap();
        lib.set_matched(a, b, true);
        assert_eq!(write(&mut c, &mut lib), 0);
        assert_eq!(live(&c), 1);
        // A track removed here takes its pairs along, but not rekordbox's; it comes back with them.
        lib.remove_tracks(&HashSet::from([a]));
        assert!(!lib.matched(a, b));
        assert!(wanted(&lib).matching_changes(lib.rekordbox_base.as_ref().unwrap()).1.is_empty());
        lib.sync_rekordbox(&read(&c, dir.path()));
        let a = lib.tracks.iter().find(|x| x.rekordbox_id.as_deref() == Some("1")).unwrap().id;
        assert!(lib.matched(a, b));
    }

    #[test]
    fn a_base_from_before_good_matches_is_read_again_first() {
        let dir = tempfile::tempdir().unwrap();
        let c = fixture(dir.path());
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert!(!lib.rekordbox_base_stale());
        let mut old = serde_json::to_value(lib.rekordbox_base.as_ref().unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("matching");
        lib.rekordbox_base = Some(serde_json::from_value(old).unwrap());
        assert!(lib.rekordbox_base_stale());
    }
}
