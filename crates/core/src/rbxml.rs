//! Import of a rekordbox collection from its XML export (File → Export Collection in xml
//! format). The `DJ_PLAYLISTS` format is Pioneer's published one: a `COLLECTION` of `TRACK`s
//! with `TEMPO` (beat grid) and `POSITION_MARK` (cues and loops) children, and a `PLAYLISTS`
//! tree of `NODE`s.

use anyhow::{bail, Context, Result};
use quick_xml::events::{BytesStart, Event};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::analysis::GridSection;
use crate::anlz::Cue;
use crate::library::{Library, Playlist, Track};

/// One track of the XML collection.
#[derive(Debug, Default, Clone)]
pub struct RbTrack {
    pub id: String,
    pub location: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub original_artist: String,
    pub lyricist: String,
    pub release_date: String,
    pub dj_play_count: u32,
    pub hot_cue_auto_load: bool,
    pub mix_name: String,
    pub message: String,
    pub publish_track_info: bool,
    pub date_created: String,
    pub genre: String,
    pub label: String,
    pub remixer: String,
    pub composer: String,
    pub comment: String,
    pub key: String,
    pub year: u16,
    pub track_number: u32,
    pub disc_number: u16,
    pub bpm: f32,
    pub duration_s: f32,
    /// 0–5 stars.
    pub rating: u8,
    /// 0 = none, 1..8 = Pink … Purple.
    pub color: u8,
    pub date_added: String,
    pub grid: Vec<GridSection>,
    pub cues: Vec<Cue>,
    /// rekordbox's My Tag ids on the track (from `master.db`; none from an XML export).
    pub my_tags: Vec<String>,
    /// Auto gain in dB (from `master.db`; none from an XML export).
    pub auto_gain: Option<f32>,
}

/// A My Tag category of rekordbox's library, with its tags (id, name), in rekordbox's order.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct RbTagCategory {
    pub id: String,
    pub name: String,
    pub tags: Vec<(String, String)>,
}

/// A playlist or folder of the XML playlist tree.
#[derive(Debug, Default, Clone)]
pub struct RbNode {
    /// rekordbox's own id for the node (`djmdPlaylist.ID`, read from `master.db`); empty
    /// from an XML export.
    pub id: String,
    pub name: String,
    pub folder: bool,
    pub children: Vec<RbNode>,
    /// Track references: `TrackID`s, or locations when the playlist is keyed by location.
    pub keys: Vec<String>,
    pub by_location: bool,
    /// The playlist's picture (`master.db` only).
    pub artwork: Option<PathBuf>,
}

#[derive(Debug, Default)]
pub struct RbCollection {
    pub tracks: Vec<RbTrack>,
    /// Children of the ROOT node.
    pub playlists: Vec<RbNode>,
    /// My Tag categories (from `master.db`; none from an XML export).
    pub my_tags: Vec<RbTagCategory>,
    /// Pairs of tracks (their ids) marked as a good match (from `master.db`).
    pub matching: Vec<(String, String)>,
}

impl RbCollection {
    pub fn playlist_count(&self) -> usize {
        fn count(n: &[RbNode]) -> usize {
            n.iter().map(|n| if n.folder { count(&n.children) } else { 1 }).sum()
        }
        count(&self.playlists)
    }
}

pub fn read(path: &Path) -> Result<RbCollection> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    parse(&bytes)
}

pub fn parse(bytes: &[u8]) -> Result<RbCollection> {
    let mut reader = quick_xml::Reader::from_reader(bytes);
    reader.config_mut().trim_text(true);
    let mut out = RbCollection::default();
    let mut buf = Vec::new();
    let mut seen_root = false;
    let mut in_collection = false;
    let mut track: Option<RbTrack> = None;
    // Open playlist nodes, the ROOT node at the bottom.
    let mut nodes: Vec<RbNode> = Vec::new();
    loop {
        let ev = reader.read_event_into(&mut buf).context("the XML is malformed")?;
        let (e, empty) = match &ev {
            Event::Start(e) => (Some(e.clone()), false),
            Event::Empty(e) => (Some(e.clone()), true),
            Event::End(e) => {
                match e.name().0 {
                    "COLLECTION" => in_collection = false,
                    "TRACK" if in_collection => out.tracks.extend(track.take().map(finish_track)),
                    "NODE" => close_node(&mut nodes, &mut out),
                    _ => {}
                }
                buf.clear();
                continue;
            }
            Event::Eof => break,
            _ => {
                buf.clear();
                continue;
            }
        };
        let e = e.unwrap();
        let a = attrs(&e)?;
        match e.name().0 {
            "DJ_PLAYLISTS" => seen_root = true,
            "COLLECTION" => in_collection = !empty,
            "TRACK" if in_collection => {
                let t = track_from(&a);
                if empty {
                    out.tracks.push(finish_track(t));
                } else {
                    track = Some(t);
                }
            }
            "TEMPO" => {
                if let Some(t) = track.as_mut() {
                    let bpm = num(&a, "Bpm") as f32;
                    if bpm > 0.0 {
                        let beat = num(&a, "Battito") as u16;
                        t.grid.push(GridSection { start_ms: num(&a, "Inizio") * 1000.0, bpm, number: beat.clamp(1, 4) });
                    }
                }
            }
            "POSITION_MARK" => {
                if let Some(t) = track.as_mut() {
                    t.cues.extend(cue_from(&a));
                }
            }
            "NODE" => {
                let node = RbNode {
                    name: a.get("Name").cloned().unwrap_or_default(),
                    folder: a.get("Type").map(String::as_str) == Some("0"),
                    by_location: a.get("KeyType").map(String::as_str) == Some("1"),
                    ..RbNode::default()
                };
                nodes.push(node);
                if empty {
                    close_node(&mut nodes, &mut out);
                }
            }
            "TRACK" => {
                // A playlist entry.
                if let (Some(n), Some(k)) = (nodes.last_mut(), a.get("Key")) {
                    n.keys.push(k.clone());
                }
            }
            _ => {}
        }
        buf.clear();
    }
    if !seen_root {
        bail!("this is not a rekordbox collection XML (no DJ_PLAYLISTS element)");
    }
    Ok(out)
}

/// Close the innermost open playlist node and attach it to its parent; the ROOT node's
/// children become the collection's playlists.
fn close_node(nodes: &mut Vec<RbNode>, out: &mut RbCollection) {
    let Some(n) = nodes.pop() else { return };
    match nodes.last_mut() {
        Some(parent) => parent.children.push(n),
        None => out.playlists = n.children,
    }
}

fn attrs(e: &BytesStart) -> Result<HashMap<String, String>> {
    let mut m = HashMap::new();
    for a in e.attributes() {
        let a = a.context("bad XML attribute")?;
        let key = a.key.0.to_string();
        let raw = a.value.to_string();
        let value = quick_xml::escape::unescape(&raw).map(|v| v.into_owned()).unwrap_or(raw);
        m.insert(key, value);
    }
    Ok(m)
}

fn num(a: &HashMap<String, String>, k: &str) -> f64 {
    a.get(k).and_then(|v| v.trim().parse().ok()).unwrap_or(0.0)
}

fn text(a: &HashMap<String, String>, k: &str) -> String {
    a.get(k).map(|v| v.trim().to_string()).unwrap_or_default()
}

fn track_from(a: &HashMap<String, String>) -> RbTrack {
    RbTrack {
        id: text(a, "TrackID"),
        location: a.get("Location").map(|l| location_path(l)).unwrap_or_default(),
        title: text(a, "Name"),
        artist: text(a, "Artist"),
        album: text(a, "Album"),
        genre: text(a, "Genre"),
        label: text(a, "Label"),
        remixer: text(a, "Remixer"),
        composer: text(a, "Composer"),
        comment: text(a, "Comments"),
        key: text(a, "Tonality"),
        year: num(a, "Year") as u16,
        track_number: num(a, "TrackNumber") as u32,
        disc_number: num(a, "DiscNumber") as u16,
        bpm: num(a, "AverageBpm") as f32,
        duration_s: num(a, "TotalTime") as f32,
        rating: rating(num(a, "Rating") as u32),
        color: color(a.get("Colour").map(String::as_str).unwrap_or("")),
        date_added: text(a, "DateAdded"),
        grid: Vec::new(),
        cues: Vec::new(),
        my_tags: Vec::new(),
        ..Default::default()
    }
}

fn finish_track(mut t: RbTrack) -> RbTrack {
    t.grid.sort_by(|a, b| a.start_ms.total_cmp(&b.start_ms));
    t.cues.sort_by_key(|c| (c.hot_cue, c.time_ms));
    t
}

/// Hot cues (`Num` 0–7), memory cues (`Num` −1) and loops (`Type` 4 with an `End`).
/// Fade-in/out markers and other types are skipped.
fn cue_from(a: &HashMap<String, String>) -> Option<Cue> {
    let kind = num(a, "Type") as i32;
    if kind != 0 && kind != 4 {
        return None;
    }
    let n = a.get("Num").and_then(|v| v.trim().parse::<i32>().ok()).unwrap_or(-1);
    let start = num(a, "Start");
    let end = a.get("End").and_then(|v| v.trim().parse::<f64>().ok());
    let hot_cue = if (0..8).contains(&n) { n as u32 + 1 } else { 0 };
    let part = |name: &str| a.get(name).and_then(|v| v.trim().parse::<u8>().ok()).map(u32::from);
    let rgb = match (part("Red"), part("Green"), part("Blue")) {
        (Some(r), Some(g), Some(b)) if hot_cue > 0 => Some(r << 16 | g << 8 | b),
        _ => None,
    };
    Some(Cue {
        hot_cue,
        time_ms: (start * 1000.0).round().max(0.0) as u32,
        loop_end_ms: end.filter(|e| kind == 4 && *e > start).map(|e| (e * 1000.0).round() as u32),
        comment: text(a, "Name"),
        active_loop: false,
        color: rgb.map_or(0, |c| crate::cue_color::from_xml(c, kind == 4)),
    })
}

/// rekordbox stores ratings as 0, 51, 102, 153, 204, 255.
fn rating(v: u32) -> u8 {
    ((v + 25) / 51).min(5) as u8
}

/// The eight colour labels, by the RGB values rekordbox writes.
fn color(hex: &str) -> u8 {
    let v = u32::from_str_radix(hex.trim().trim_start_matches("0x").trim_start_matches("0X"), 16).unwrap_or(0);
    match v {
        0xFF007F => 1,
        0xFF0000 => 2,
        0xFFA500 => 3,
        0xFFFF00 => 4,
        0x00FF00 => 5,
        0x25FDE9 => 6,
        0x0000FF => 7,
        0x660099 => 8,
        _ => 0,
    }
}

/// `file://localhost/Users/me/Music/a%20b.mp3` → `/Users/me/Music/a b.mp3`.
pub(crate) fn location_path(loc: &str) -> PathBuf {
    let rest = loc.strip_prefix("file://localhost").or_else(|| loc.strip_prefix("file://")).unwrap_or(loc);
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    let s = String::from_utf8_lossy(&out).into_owned();
    // Windows paths come as `/C:/Music/…`.
    let s = if s.len() > 2 && s.as_bytes()[0] == b'/' && s.as_bytes()[2] == b':' { s[1..].to_string() } else { s };
    // On Windows, with its own separators, so it matches the paths in the collection.
    let s = if cfg!(windows) { s.replace('/', "\\") } else { s };
    PathBuf::from(s)
}

/// What an import did.
#[derive(Debug, Default)]
pub struct ImportReport {
    pub added: Vec<u32>,
    pub updated: Vec<u32>,
    /// XML tracks whose file is not on this computer.
    pub missing: Vec<PathBuf>,
    pub playlists: usize,
}

/// Default name of the folder for the imported playlist tree.
pub const IMPORT_FOLDER: &str = "rekordbox";

impl Library {
    /// The folder created by the most recent rekordbox XML import with playlists.
    pub fn rekordbox_import_folder(&self) -> Option<&Playlist> {
        let id = self.rekordbox_import_folder_id?;
        self.playlists.iter().find(|p| p.id == id && p.is_folder)
    }

    /// Bring a rekordbox collection in: new tracks are added, tracks already here (same file)
    /// take rekordbox's tags, rating, colour, cues and beat grid. The playlist tree goes into a
    /// dedicated folder. Beat grids wait in `Track::imported_grid` until the track's
    /// analysis exists (see `take_imported_grid`).
    pub fn import_rekordbox(&mut self, rb: &RbCollection) -> ImportReport {
        let mut report = ImportReport::default();
        let by_key = self.import_rb_tracks(rb, &mut report, false, None);
        if let Some(old) = self.rekordbox_import_folder().map(|p| p.id) {
            self.delete_node(old);
        }
        if !rb.playlists.is_empty() {
            let mut name = IMPORT_FOLDER.to_owned();
            let mut suffix = 2;
            while self.playlists.iter().any(|p| p.parent == 0 && p.name == name) {
                name = format!("{IMPORT_FOLDER} ({suffix})");
                suffix += 1;
            }
            let root = self.create_node(&name, 0, true);
            self.rekordbox_import_folder_id = Some(root);
            for n in &rb.playlists {
                report.playlists += self.add_rb_node(n, root, &by_key);
            }
        }
        report
    }

    /// Mirror rekordbox's own library (read from its `master.db`): its tracks come in or are
    /// updated as by an import, and its playlist tree sits at the top of the tree as rekordbox
    /// has it, without an import folder. Each playlist and folder is matched to the one made
    /// last time by rekordbox's id, so it keeps its place and id here; ones rekordbox no longer
    /// has are removed, and playlists made in rekordcraft are left alone. A track's analysis
    /// is rewritten only when rekordbox's beat grid for it changed. The folder an XML import
    /// made (the same playlists, from before) is replaced.
    pub fn sync_rekordbox(&mut self, rb: &RbCollection) -> ImportReport {
        let base = self.rekordbox_base.take();
        let mut theirs = crate::rbsync::Base::from_rb(rb);
        let mut report = ImportReport::default();
        let tag_map = self.sync_rb_my_tags(rb, &theirs, base.as_ref());
        // Tracks new here, and ones added here again: rekordbox's data for them is taken.
        let linked: HashSet<u32> = {
            let agreed = |rb: &String| base.as_ref().is_some_and(|b| b.tracks.contains_key(rb));
            self.tracks.iter().filter(|t| t.rekordbox_id.as_ref().is_some_and(agreed)).map(|t| t.id).collect()
        };
        let fresh = |id: &u32| !linked.contains(id);
        let by_key = self.import_rb_tracks(rb, &mut report, true, base.as_ref());
        theirs.leave_out_absent(|id| by_key.contains_key(id));
        // Each track's My Tags: rekordbox's when it changed them, else ours.
        let tags_lost = base.as_ref().is_some_and(|b| !b.fields.is_empty() && b.track_tags.is_empty());
        for x in &rb.tracks {
            let mut theirs_tags = x.my_tags.clone();
            theirs_tags.sort();
            let Some(id) = by_key.get(&x.id).copied() else { continue };
            if !fresh(&id) && base.as_ref().and_then(|b| b.track_tags.get(&x.id)) == Some(&theirs_tags) {
                continue;
            }
            let linked: HashSet<u32> = tag_map.values().copied().collect();
            if let Some(t) = self.track_mut(id) {
                // Tags made here and not yet in rekordbox stay; all of them when it is not known
                // any more which ones the two agreed on.
                let mut tags: Vec<u32> = t.tags.iter().copied().filter(|x| tags_lost || !linked.contains(x)).collect();
                tags.extend(x.my_tags.iter().filter_map(|rb| tag_map.get(rb)));
                let mut seen = HashSet::new();
                tags.retain(|x| seen.insert(*x));
                t.tags = tags;
            }
        }
        // Good matches: what rekordbox added or took off since the last read; all of its pairs
        // for a track that is new here.
        let agreed = base.as_ref().and_then(|b| b.matching.clone()).unwrap_or_default();
        let now = theirs.matching.clone().unwrap_or_default();
        for (a, b) in agreed.union(&now) {
            let (Some(x), Some(y)) = (by_key.get(a).copied(), by_key.get(b).copied()) else { continue };
            let pair = (a.clone(), b.clone());
            let on = now.contains(&pair);
            if on != agreed.contains(&pair) || on && [x, y].iter().any(fresh) {
                self.set_matched(x, y, on);
            }
        }
        if let Some(old) = self.rekordbox_import_folder().map(|p| p.id) {
            self.delete_node(old);
            self.rekordbox_import_folder_id = None;
        }
        let mut seen: Vec<u32> = Vec::new();
        let mut adopt: HashSet<u32> = HashSet::new();
        for n in &rb.playlists {
            report.playlists += self.sync_rb_node(n, 0, &by_key, &theirs, base.as_ref(), &mut seen, &mut adopt);
        }
        // Gone from rekordbox: removed; what the user put inside such a folder moves up.
        let keep: HashSet<u32> = seen.iter().copied().collect();
        let gone: Vec<u32> = self
            .playlists
            .iter()
            .filter(|p| p.rekordbox_id.as_ref().is_some_and(|rb| !theirs.playlists.contains_key(rb)) && !keep.contains(&p.id))
            .map(|p| p.id)
            .collect();
        for g in &gone {
            let up = self.playlists.iter().find(|p| p.id == *g).map(|p| p.parent).unwrap_or(0);
            for p in self.playlists.iter_mut().filter(|p| p.parent == *g && p.rekordbox_id.is_none()) {
                p.parent = up;
            }
        }
        for g in gone {
            self.delete_node(g);
        }
        // Where rekordbox's order changed, its children take rekordbox's order (the tree shows
        // children in list order). Of rekordcraft's own ones there, those standing above all that
        // both already had (just made here) stay on top, the others follow.
        for parent in adopt {
            let slots: Vec<usize> = self.playlists.iter().enumerate().filter(|(_, p)| p.parent == parent).map(|(i, _)| i).collect();
            let mut kids: Vec<crate::library::Playlist> = slots.iter().map(|i| self.playlists[*i].clone()).collect();
            let shared = |p: &crate::library::Playlist| p.rekordbox_id.as_ref().is_some_and(|rb| base.as_ref().is_some_and(|b| b.playlists.contains_key(rb)));
            let on_top: HashSet<u32> = match kids.iter().position(shared) {
                Some(n) => kids[..n].iter().filter(|p| p.rekordbox_id.is_none()).map(|p| p.id).collect(),
                None => HashSet::new(),
            };
            kids.sort_by_key(|p| match p.rekordbox_id.as_ref().and_then(|rb| theirs.playlists.get(rb)) {
                Some(n) => (1, n.index),
                None if on_top.contains(&p.id) => (0, 0),
                None => (2, 0),
            });
            for (slot, p) in slots.into_iter().zip(kids) {
                self.playlists[slot] = p;
            }
        }
        self.rekordbox_base = Some(theirs);
        report
    }

    /// rekordbox's My Tag categories and tags. A category is matched to this library's by
    /// rekordbox's id, else by place (there are four); a tag by rekordbox's id, else by name in
    /// its category, else made. What rekordbox changed is taken, the rest stays as here; tags
    /// rekordbox deleted are deleted. Returns rekordbox's tag ids mapped to ids here.
    fn sync_rb_my_tags(&mut self, rb: &RbCollection, theirs: &crate::rbsync::Base, base: Option<&crate::rbsync::Base>) -> HashMap<String, u32> {
        let mut map = HashMap::new();
        for (ci, rc) in rb.my_tags.iter().enumerate() {
            let li = self
                .my_tags
                .iter()
                .position(|c| c.rekordbox_id.as_deref() == Some(rc.id.as_str()))
                .or_else(|| self.my_tags.get(ci).filter(|c| c.rekordbox_id.is_none()).map(|_| ci));
            let Some(li) = li else { continue };
            if base.and_then(|b| b.categories.get(&rc.id)) != Some(&rc.name) {
                self.my_tags[li].name = rc.name.clone();
            }
            self.my_tags[li].rekordbox_id = Some(rc.id.clone());
            let mut reorder = base.is_none_or(|b| !b.categories.contains_key(&rc.id));
            for (tid, tname) in &rc.tags {
                let now = theirs.my_tags.get(tid);
                let was = base.and_then(|b| b.my_tags.get(tid));
                let there = was != now;
                let found = self.my_tags.iter().enumerate().find_map(|(c, cat)| cat.tags.iter().position(|t| t.rekordbox_id.as_deref() == Some(tid.as_str())).map(|i| (c, i)));
                let id = match found {
                    Some((c, i)) => {
                        let id = self.my_tags[c].tags[i].id;
                        if there {
                            let mut t = self.my_tags[c].tags.remove(i);
                            t.name = tname.clone();
                            let len = self.my_tags[li].tags.len();
                            let at = if c == li { i.min(len) } else { len };
                            self.my_tags[li].tags.insert(at, t);
                            reorder = true;
                        }
                        id
                    }
                    // Deleted here, unchanged there: the deletion is written to rekordbox later.
                    None if was.is_some() && !there => continue,
                    None => {
                        reorder = true;
                        match self.my_tags[li].tags.iter_mut().find(|t| t.rekordbox_id.is_none() && &t.name == tname) {
                            Some(t) => {
                                t.rekordbox_id = Some(tid.clone());
                                t.id
                            }
                            None => {
                                let cat = self.my_tags[li].id;
                                let id = self.add_tag(cat, tname);
                                if let Some(t) = self.my_tags[li].tags.iter_mut().find(|t| t.id == id) {
                                    t.rekordbox_id = Some(tid.clone());
                                }
                                id
                            }
                        }
                    }
                };
                map.insert(tid.clone(), id);
            }
            if reorder {
                let pos = |t: &crate::library::MyTag| t.rekordbox_id.as_ref().and_then(|rb| theirs.my_tags.get(rb)).map_or(usize::MAX, |n| n.index);
                self.my_tags[li].tags.sort_by_key(pos);
            }
        }
        // The first time My Tags are synced, rekordcraft's own starting tags that rekordbox
        // does not have (deleted there) and no track uses are dropped rather than written to
        // rekordbox; tags made here go there.
        if !rb.my_tags.is_empty() && base.is_none_or(|b| b.categories.is_empty()) {
            let defaults: HashSet<String> = crate::library::default_my_tags().into_iter().flat_map(|c| c.tags).map(|t| t.name).collect();
            let used: HashSet<u32> = self.tracks.iter().flat_map(|t| t.tags.iter().copied()).collect();
            let unused: Vec<u32> = self.my_tags.iter().flat_map(|c| &c.tags).filter(|t| t.rekordbox_id.is_none() && defaults.contains(&t.name) && !used.contains(&t.id)).map(|t| t.id).collect();
            for id in unused {
                self.delete_tag(id);
            }
        }
        // Gone from rekordbox: deleted here, off every track.
        let gone: Vec<u32> = self
            .my_tags
            .iter()
            .flat_map(|c| &c.tags)
            .filter(|t| t.rekordbox_id.as_ref().is_some_and(|rb| !theirs.my_tags.contains_key(rb)))
            .map(|t| t.id)
            .collect();
        for id in gone {
            self.delete_tag(id);
        }
        map
    }

    /// One node of rekordbox's tree. What rekordbox changed since the two last agreed (or
    /// everything, the first time) is taken; what it did not change keeps this library's
    /// version, which is written back later. A node deleted here that rekordbox did not change
    /// stays deleted.
    #[allow(clippy::too_many_arguments)]
    fn sync_rb_node(
        &mut self,
        n: &RbNode,
        parent: u32,
        by_key: &HashMap<String, u32>,
        theirs: &crate::rbsync::Base,
        base: Option<&crate::rbsync::Base>,
        seen: &mut Vec<u32>,
        adopt: &mut HashSet<u32>,
    ) -> usize {
        let rb_state = theirs.playlists.get(&n.id);
        let was = base.and_then(|b| b.playlists.get(&n.id));
        let placed_there = was.is_none() || was.map(|w| (&w.name, &w.parent, w.index, w.folder)) != rb_state.map(|r| (&r.name, &r.parent, r.index, r.folder));
        let tracks_there = was.is_none() || was.map(|w| &w.tracks) != rb_state.map(|r| &r.tracks);
        let found = self.playlists.iter().find(|p| p.rekordbox_id.as_deref() == Some(n.id.as_str()) && !n.id.is_empty()).map(|p| p.id);
        let id = match found {
            Some(id) => {
                if placed_there {
                    if let Some(p) = self.playlist_mut(id) {
                        p.name = n.name.clone();
                        p.parent = parent;
                        p.is_folder = n.folder;
                    }
                    adopt.insert(parent);
                }
                id
            }
            // Deleted here, unchanged there: the deletion is written to rekordbox later.
            None if was.is_some() && !placed_there && !tracks_there => return 0,
            None => {
                let id = self.create_node(&n.name, parent, n.folder);
                if let Some(p) = self.playlist_mut(id) {
                    p.rekordbox_id = Some(n.id.clone());
                }
                adopt.insert(parent);
                id
            }
        };
        seen.push(id);
        if n.folder {
            return n.children.iter().map(|c| self.sync_rb_node(c, id, by_key, theirs, base, seen, adopt)).sum();
        }
        if tracks_there || found.is_none() {
            let ids: Vec<u32> = n.keys.iter().filter_map(|k| by_key.get(k)).copied().collect();
            if let Some(p) = self.playlist_mut(id) {
                p.track_ids = ids;
            }
        }
        self.take_rb_artwork(id, n);
        1
    }

    /// The playlist's picture, when it is another one in rekordbox than the last time. One
    /// that cannot be read is tried again on the next sync.
    fn take_rb_artwork(&mut self, id: u32, n: &RbNode) {
        let bytes = match n.artwork.as_ref().map(std::fs::read) {
            Some(Err(_)) => return,
            read => read.and_then(Result::ok),
        };
        let theirs = bytes.as_deref().map(crate::artwork::md5_hex);
        if self.playlists.iter().any(|p| p.id == id && p.rekordbox_artwork == theirs) || self.store_playlist_artwork(id, bytes.as_deref()).is_err() {
            return;
        }
        if let Some(p) = self.playlist_mut(id) {
            p.rekordbox_artwork = theirs;
            p.artwork_edited = false;
        }
    }

    /// Bring the collection's tracks in (new files added, known ones take rekordbox's data);
    /// returns rekordbox's track keys mapped to ids here. `grids_once`: take a track's beat
    /// grid only when it differs from the one taken last time.
    /// `base` (a sync): a track's rating, colour and comment changed here and not in rekordbox
    /// since the two last agreed stay as they are here.
    fn import_rb_tracks(&mut self, rb: &RbCollection, report: &mut ImportReport, grids_once: bool, base: Option<&crate::rbsync::Base>) -> HashMap<String, u32> {
        let mut by_key: HashMap<String, u32> = HashMap::new();
        let mut by_path: HashMap<PathBuf, u32> = self.tracks.iter().map(|t| (t.path.clone(), t.id)).collect();
        // A track whose file was found again on one side only: known by rekordbox's id.
        let by_id: HashMap<String, u32> = if grids_once { self.tracks.iter().filter_map(|t| Some((t.rekordbox_id.clone()?, t.id))).collect() } else { HashMap::new() };
        for x in &rb.tracks {
            let path = x.location.canonicalize().unwrap_or_else(|_| x.location.clone());
            let mut known = by_path.get(&path).copied();
            if known.is_none() {
                known = by_id.get(&x.id).copied().filter(|id| {
                    let Some(t) = self.track_mut(*id) else { return false };
                    if t.path.is_file() {
                        return !path.is_file();
                    }
                    if path.is_file() {
                        t.path = path.clone();
                    }
                    true
                });
            }
            if known.is_some() {
                self.rekordbox_left.remove(&x.id);
            } else if grids_once && self.rekordbox_left.contains(&x.id) {
                continue;
            }
            // A track that is new here has nothing edited here, even if both once agreed on it
            // (it was removed here since): rekordbox's data is taken, not overwritten.
            // Nor does one that was added again and is not linked yet.
            let base = base.filter(|_| known.and_then(|id| self.track(id)).is_some_and(|t| t.rekordbox_id.as_ref() == Some(&x.id)));
            let id = match known {
                Some(id) => {
                    report.updated.push(id);
                    id
                }
                None if path.is_file() => {
                    let mut t = crate::library::read_tags(&path);
                    t.path = path.clone();
                    t.date_added = x.date_added.clone();
                    let id = self.add_track(t);
                    by_path.insert(path.clone(), id);
                    self.refresh_artwork(id);
                    report.added.push(id);
                    id
                }
                None => {
                    report.missing.push(x.location.clone());
                    continue;
                }
            };
            let grid_hash = grid_hash(&x.grid);
            let same_grid = grids_once && self.rekordbox_grids.get(&id) == Some(&grid_hash);
            let unchanged_there = base.and_then(|b| b.tracks.get(&x.id)) == Some(&crate::rbsync::TrackFields::of_rb(x));
            let cues_unchanged_there = base.and_then(|b| b.cues.get(&x.id)) == Some(&crate::rbsync::cue_keys(&x.cues));
            if let Some(t) = self.track_mut(id) {
                let ours = (t.rating, t.color, t.comment.clone());
                let our_cues = t.cues.clone();
                let our_tags = crate::rbsync::TagFields::of_track(t);
                apply(t, x);
                // One set here stays.
                t.auto_gain = t.auto_gain.or(x.auto_gain);
                // Tags are synced both ways: rekordbox's as they are (empty too) when it changed
                // them, else ours.
                if grids_once {
                    our_tags.merged(crate::rbsync::TagFields::of_rb(x), base, &x.id).put(t);
                }
                // Cues are synced both ways: rekordbox's as they are (none too) when it changed
                // them, else ours.
                if grids_once {
                    t.cues = if cues_unchanged_there { our_cues } else { x.cues.clone() };
                }
                // Synced both ways, so taken as rekordbox has it, an empty comment too.
                if grids_once {
                    t.comment = x.comment.clone();
                }
                if unchanged_there {
                    (t.rating, t.color, t.comment) = ours;
                }
                if grids_once {
                    t.mix_name = x.mix_name.clone();
                    t.message = x.message.clone();
                    t.publish_track_info = x.publish_track_info;
                    t.date_created = x.date_created.clone();
                    t.rekordbox_id = Some(x.id.clone());
                }
                if same_grid {
                    t.imported_grid.clear();
                }
            }
            if !same_grid {
                self.apply_imported_grid(id);
                if grids_once && !x.grid.is_empty() {
                    self.rekordbox_grids.insert(id, grid_hash);
                }
            }
            by_key.insert(x.id.clone(), id);
            by_key.insert(x.location.to_string_lossy().into_owned(), id);
        }
        by_key
    }

    fn add_rb_node(&mut self, n: &RbNode, parent: u32, by_key: &HashMap<String, u32>) -> usize {
        let id = self.create_node(&n.name, parent, n.folder);
        if n.folder {
            return n.children.iter().map(|c| self.add_rb_node(c, id, by_key)).sum();
        }
        let ids: Vec<u32> = n
            .keys
            .iter()
            .filter_map(|k| if n.by_location { by_key.get(&location_path(k).to_string_lossy().into_owned()) } else { by_key.get(k) })
            .copied()
            .collect();
        if let Some(p) = self.playlist_mut(id) {
            p.track_ids = ids;
        }
        1
    }
}

/// A beat grid's fingerprint, to tell whether rekordbox changed it.
pub(crate) fn grid_hash(grid: &[GridSection]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for g in grid {
        g.start_ms.to_bits().hash(&mut h);
        g.bpm.to_bits().hash(&mut h);
        g.number.hash(&mut h);
    }
    h.finish()
}

/// rekordbox's data wins over what is here; empty XML fields keep ours.
fn apply(t: &mut Track, x: &RbTrack) {
    let set = |dst: &mut String, src: &str| {
        if !src.is_empty() {
            *dst = src.to_string();
        }
    };
    set(&mut t.title, &x.title);
    set(&mut t.artist, &x.artist);
    set(&mut t.album, &x.album);
    set(&mut t.genre, &x.genre);
    set(&mut t.label, &x.label);
    set(&mut t.remixer, &x.remixer);
    set(&mut t.composer, &x.composer);
    set(&mut t.comment, &x.comment);
    if !x.key.is_empty() {
        t.key = crate::key::classic(&x.key);
    }
    if x.year > 0 {
        t.year = x.year;
    }
    if x.track_number > 0 {
        t.track_number = x.track_number;
    }
    if x.disc_number > 0 {
        t.disc_number = x.disc_number;
    }
    if x.bpm > 0.0 {
        t.bpm = x.bpm;
    }
    if x.duration_s > 0.0 && t.duration_s <= 0.0 {
        t.duration_s = x.duration_s;
    }
    // rekordbox's Date Added, so the collection sorts by it as rekordbox's does.
    set(&mut t.date_added, &x.date_added);
    t.rating = x.rating;
    t.color = x.color;
    if !x.cues.is_empty() {
        t.cues = x.cues.clone();
    }
    if !x.grid.is_empty() {
        t.imported_grid = x.grid.clone();
    }
}

/// The collection as rekordbox's XML (its File → Export Collection in xml format): every track
/// with its beat grid and cues, and the playlist tree. rekordbox and other DJ software can
/// import the file.
/// `with_grid`: write each track's beat grid as its tempo changes (rekordbox's "BPM change points").
pub fn to_xml(lib: &Library, with_grid: bool) -> String {
    use std::fmt::Write as _;
    let esc = |v: &str| quick_xml::escape::escape(v).into_owned();
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<DJ_PLAYLISTS Version=\"1.0.0\">\n");
    let _ = writeln!(x, "  <PRODUCT Name=\"rekordcraft\" Version=\"{}\" Company=\"\"/>", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(x, "  <COLLECTION Entries=\"{}\">", lib.tracks.len());
    for t in &lib.tracks {
        let ext = crate::library::extension(&t.path).to_uppercase();
        let _ = write!(
            x,
            "    <TRACK TrackID=\"{}\" Name=\"{}\" Artist=\"{}\" Composer=\"{}\" Album=\"{}\" Grouping=\"\" Genre=\"{}\" Kind=\"{} File\" Size=\"{}\" TotalTime=\"{}\" DiscNumber=\"{}\" TrackNumber=\"{}\" Year=\"{}\" AverageBpm=\"{:.2}\" DateAdded=\"{}\" BitRate=\"{}\" SampleRate=\"{}\" Comments=\"{}\" PlayCount=\"0\" Rating=\"{}\" Location=\"{}\" Remixer=\"{}\" Tonality=\"{}\" Label=\"{}\" Mix=\"\"",
            t.id,
            esc(&t.title),
            esc(&t.artist),
            esc(&t.composer),
            esc(&t.album),
            esc(&t.genre),
            esc(&ext),
            t.file_size,
            t.duration_s.round() as u32,
            t.disc_number,
            t.track_number,
            t.year,
            t.bpm,
            esc(&t.date_added),
            t.bitrate,
            t.sample_rate,
            esc(&t.comment),
            u32::from(t.rating.min(5)) * 51,
            esc(&location_url(&t.path)),
            esc(&t.remixer),
            esc(&t.key),
            esc(&t.label),
        );
        if let Some(c) = colour_hex(t.color) {
            let _ = write!(x, " Colour=\"{c}\"");
        }
        let grid = if !with_grid { Vec::new() } else { lib.load_analysis(t.id).map(|a| a.sections()).filter(|g| !g.is_empty()).unwrap_or_else(|| t.imported_grid.clone()) };
        if grid.is_empty() && t.cues.is_empty() {
            x.push_str("/>\n");
            continue;
        }
        x.push_str(">\n");
        for g in &grid {
            let _ = writeln!(x, "      <TEMPO Inizio=\"{:.3}\" Bpm=\"{:.2}\" Metro=\"4/4\" Battito=\"{}\"/>", g.start_ms / 1000.0, g.bpm, g.number.clamp(1, 4));
        }
        for c in &t.cues {
            let num = if c.hot_cue > 0 { c.hot_cue as i32 - 1 } else { -1 };
            let start = f64::from(c.time_ms) / 1000.0;
            let own = crate::cue_color::screen(c.color).filter(|_| c.hot_cue > 0);
            let rgb = own.map_or(String::new(), |c| format!(" Red=\"{}\" Green=\"{}\" Blue=\"{}\"", c >> 16, c >> 8 & 0xff, c & 0xff));
            match c.loop_end_ms {
                Some(e) => {
                    let _ = writeln!(x, "      <POSITION_MARK Name=\"{}\" Type=\"4\" Start=\"{start:.3}\" End=\"{:.3}\" Num=\"{num}\"{rgb}/>", esc(&c.comment), f64::from(e) / 1000.0);
                }
                None => {
                    let _ = writeln!(x, "      <POSITION_MARK Name=\"{}\" Type=\"0\" Start=\"{start:.3}\" Num=\"{num}\"{rgb}/>", esc(&c.comment));
                }
            }
        }
        x.push_str("    </TRACK>\n");
    }
    x.push_str("  </COLLECTION>\n  <PLAYLISTS>\n");
    fn node(lib: &Library, parent: u32, depth: usize, x: &mut String) {
        let esc = |v: &str| quick_xml::escape::escape(v).into_owned();
        let pad = "  ".repeat(depth);
        for p in lib.children(parent) {
            if p.is_folder {
                let n = lib.children(p.id).len();
                let _ = writeln!(x, "{pad}<NODE Type=\"0\" Name=\"{}\" Count=\"{n}\">", esc(&p.name));
                node(lib, p.id, depth + 1, x);
                let _ = writeln!(x, "{pad}</NODE>");
            } else {
                let _ = writeln!(x, "{pad}<NODE Name=\"{}\" Type=\"1\" KeyType=\"0\" Entries=\"{}\">", esc(&p.name), p.track_ids.len());
                for id in &p.track_ids {
                    let _ = writeln!(x, "{pad}  <TRACK Key=\"{id}\"/>");
                }
                let _ = writeln!(x, "{pad}</NODE>");
            }
        }
    }
    let _ = writeln!(x, "    <NODE Type=\"0\" Name=\"ROOT\" Count=\"{}\">", lib.children(0).len());
    node(lib, 0, 3, &mut x);
    x.push_str("    </NODE>\n  </PLAYLISTS>\n</DJ_PLAYLISTS>\n");
    x
}

/// `/Users/me/a b.mp3` → `file://localhost/Users/me/a%20b.mp3`;
/// `C:\Music\a.mp3` → `file://localhost/C:/Music/a.mp3` (on Windows).
fn location_url(p: &Path) -> String {
    let mut path = p.to_string_lossy().into_owned();
    if cfg!(windows) {
        path = path.replace('\\', "/");
    }
    if !path.starts_with('/') {
        path.insert(0, '/');
    }
    let b = path.as_bytes();
    let drive = b.len() > 2 && b[1].is_ascii_alphabetic() && b[2] == b':';
    let mut out = String::from("file://localhost");
    for (i, &b) in path.as_bytes().iter().enumerate() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) || (drive && i == 2) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The RGB value rekordbox writes for a colour label.
fn colour_hex(c: u8) -> Option<&'static str> {
    Some(match c {
        1 => "0xFF007F",
        2 => "0xFF0000",
        3 => "0xFFA500",
        4 => "0xFFFF00",
        5 => "0x00FF00",
        6 => "0x25FDE9",
        7 => "0x0000FF",
        8 => "0x660099",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<DJ_PLAYLISTS Version="1.0.0">
  <PRODUCT Name="rekordbox" Version="6.8.5" Company="AlphaTheta"/>
  <COLLECTION Entries="2">
    <TRACK TrackID="11" Name="Whisper &amp; Co" Artist="Locked Club" Tonality="8A" AverageBpm="125.00" TotalTime="294"
           Rating="204" Colour="0x25FDE9" DateAdded="2024-03-01" Comments="peak"
           Location="file://localhost/Users/me/Music/Locked%20Club%20-%20%D0%A2%D0%B5%D1%81%D1%82.mp3">
      <TEMPO Inizio="0.120" Bpm="125.00" Metro="4/4" Battito="1"/>
      <TEMPO Inizio="120.120" Bpm="126.00" Metro="4/4" Battito="3"/>
      <POSITION_MARK Name="Drop" Type="0" Start="64.120" Num="0" Red="40" Green="226" Blue="20"/>
      <POSITION_MARK Name="" Type="0" Start="0.120" Num="-1"/>
      <POSITION_MARK Name="" Type="4" Start="32.120" End="39.800" Num="1"/>
    </TRACK>
    <TRACK TrackID="12" Name="Other" Location="file://localhost/C:/Music/b.mp3"/>
  </COLLECTION>
  <PLAYLISTS>
    <NODE Type="0" Name="ROOT" Count="2">
      <NODE Name="Sets" Type="0" Count="1">
        <NODE Name="Friday" Type="1" KeyType="0" Entries="2">
          <TRACK Key="12"/>
          <TRACK Key="11"/>
        </NODE>
      </NODE>
      <NODE Name="Empty" Type="1" KeyType="0" Entries="0"/>
    </NODE>
  </PLAYLISTS>
</DJ_PLAYLISTS>"#;

    #[test]
    fn parses_collection() {
        let c = parse(XML.as_bytes()).unwrap();
        assert_eq!(c.tracks.len(), 2);
        let t = &c.tracks[0];
        assert_eq!(t.title, "Whisper & Co");
        assert_eq!(t.location, PathBuf::from("/Users/me/Music/Locked Club - Тест.mp3"));
        assert_eq!((t.rating, t.color, t.bpm), (4, 6, 125.0));
        assert_eq!(t.grid.len(), 2);
        assert_eq!(t.grid[1], GridSection { start_ms: 120_120.0, bpm: 126.0, number: 3 });
        assert_eq!(t.cues.len(), 3);
        assert_eq!((t.cues[0].hot_cue, t.cues[0].time_ms), (0, 120));
        assert_eq!((t.cues[1].hot_cue, t.cues[1].comment.as_str()), (1, "Drop"));
        assert_eq!((t.cues[2].hot_cue, t.cues[2].loop_end_ms), (2, Some(39_800)));
        assert_eq!(c.tracks[1].location, PathBuf::from("C:/Music/b.mp3"));
        assert_eq!(c.playlists.len(), 2);
        assert!(c.playlists[0].folder);
        assert_eq!(c.playlists[0].children[0].keys, ["12", "11"]);
        assert_eq!(c.playlist_count(), 2);
    }

    #[test]
    fn rejects_other_xml() {
        assert!(parse(b"<MASTER_PLAYLIST/>").is_err());
    }

    /// A short silent 16-bit stereo WAV.
    fn write_wav(path: &Path, seconds: u32) {
        let rate = 44_100u32;
        let data = vec![0u8; (rate * seconds * 4) as usize];
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend((36 + data.len() as u32).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(rate.to_le_bytes());
        b.extend((rate * 4).to_le_bytes());
        b.extend(4u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend((data.len() as u32).to_le_bytes());
        b.extend(data);
        std::fs::write(path, b).unwrap();
    }

    #[test]
    fn imports_into_library() {
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("Locked Club - Тест.wav");
        write_wav(&audio, 30);
        let audio = audio.canonicalize().unwrap();
        let loc = format!("file://localhost{}", audio.display()).replace(' ', "%20").replace("Тест", "%D0%A2%D0%B5%D1%81%D1%82");
        let xml = XML.replace("file://localhost/Users/me/Music/Locked%20Club%20-%20%D0%A2%D0%B5%D1%81%D1%82.mp3", &loc);
        let rb = parse(xml.as_bytes()).unwrap();
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        let r = lib.import_rekordbox(&rb);
        assert_eq!((r.added.len(), r.updated.len(), r.missing.len(), r.playlists), (1, 0, 1, 2));
        let id = r.added[0];
        let t = lib.track(id).unwrap();
        assert_eq!((t.title.as_str(), t.key.as_str(), t.rating, t.date_added.as_str()), ("Whisper & Co", "Am", 4, "2024-03-01"));
        assert_eq!(t.cues.len(), 3);
        assert_eq!(t.imported_grid.len(), 2);
        // Playlist tree under the "rekordbox" folder; the missing track is left out.
        let root = lib.playlists.iter().find(|p| p.name == IMPORT_FOLDER).unwrap().id;
        let sets = lib.children(root)[0].id;
        let friday = lib.children(sets)[0];
        assert_eq!((friday.name.as_str(), friday.track_ids.clone()), ("Friday", vec![id]));

        // Once the analysis exists the grid goes into it.
        let mut a = crate::analysis::Analysis { duration_s: 30.0, bpm: 120.0, ..Default::default() };
        a.regrid(0.0, 120.0);
        lib.store_analysis(id, &a).unwrap();
        assert!(lib.apply_imported_grid(id));
        let a = lib.load_analysis(id).unwrap();
        assert_eq!(a.beats[0].time_ms, 120);
        assert_eq!(a.beats[0].number, 1);
        assert!((a.bpm - 125.0).abs() < 0.01);
        assert!(lib.track(id).unwrap().imported_grid.is_empty());

        // Importing again updates the same track and replaces the folder.
        let r = lib.import_rekordbox(&rb);
        assert_eq!((r.added.len(), r.updated.len()), (0, 1));
        assert_eq!(lib.playlists.iter().filter(|p| p.name == IMPORT_FOLDER).count(), 1);
    }

    #[test]
    fn mirrors_rekordbox_playlists_at_the_top_by_their_ids() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.wav");
        let b = dir.path().join("b.wav");
        write_wav(&a, 5);
        write_wav(&b, 5);
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        // Tracks already here keep their ids but take rekordbox's Date Added.
        let known = lib.add_track(Track { path: a.canonicalize().unwrap(), date_added: "2026-12-03".into(), ..Default::default() });
        let mine = lib.create_node("Made here", 0, false);
        // An earlier XML import's folder holds the same playlists: it goes.
        lib.import_rekordbox(&RbCollection { tracks: vec![], playlists: vec![RbNode { name: "Old".into(), ..Default::default() }], ..Default::default() });
        let track = |id: &str, p: &Path, date: &str| RbTrack { id: id.into(), location: p.to_path_buf(), title: id.into(), date_added: date.into(), ..Default::default() };
        let node = |id: &str, name: &str, keys: &[&str]| RbNode { id: id.into(), name: name.into(), keys: keys.iter().map(|k| k.to_string()).collect(), ..Default::default() };
        let mut rb = RbCollection {
            tracks: vec![track("1", &a, "2024-02-23"), track("2", &b, "2024-03-01")],
            playlists: vec![
                node("p1", "First", &["2", "1"]),
                RbNode { id: "f".into(), name: "Folder".into(), folder: true, children: vec![node("p2", "Inner", &["1"])], ..Default::default() },
                node("p3", "Last", &[]),
            ],
            ..Default::default()
        };
        let r = lib.sync_rekordbox(&rb);
        assert_eq!((r.added.len(), r.updated.len(), r.playlists), (1, 1, 3));
        assert!(lib.rekordbox_import_folder().is_none() && !lib.playlists.iter().any(|p| p.name == IMPORT_FOLDER), "the XML import folder is replaced");
        assert_eq!(lib.track(known).unwrap().date_added, "2024-02-23", "rekordbox's Date Added");
        let top: Vec<&str> = lib.children(0).iter().map(|p| p.name.as_str()).collect();
        assert_eq!(top, ["First", "Folder", "Last", "Made here"], "rekordbox's tree at the top in its order, then rekordcraft's own");
        let first = lib.children(0)[0];
        let b_id = r.added[0];
        assert_eq!(first.track_ids, vec![b_id, known]);
        let (first_id, folder_id) = (first.id, lib.children(0)[1].id);
        assert_eq!(lib.children(folder_id)[0].name, "Inner");

        // rekordbox renames one, moves "Last" to the front and deletes the folder: the same
        // playlists here follow, by rekordbox's ids.
        rb.playlists = vec![node("p3", "Last", &["1"]), node("p1", "First renamed", &["1"])];
        lib.track_mut(known).unwrap().auto_gain = Some(1.5);
        (rb.tracks[0].auto_gain, rb.tracks[1].auto_gain) = (Some(-3.0), Some(-4.0));
        let r = lib.sync_rekordbox(&rb);
        assert_eq!([known, b_id].map(|id| lib.track(id).unwrap().auto_gain), [Some(1.5), Some(-4.0)], "an auto gain set here stays");
        assert_eq!((r.added.len(), r.updated.len()), (0, 2));
        let top: Vec<(String, u32)> = lib.children(0).iter().map(|p| (p.name.clone(), p.id)).collect();
        assert_eq!(top[1], ("First renamed".to_string(), first_id), "same playlist, renamed");
        assert_eq!(top.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["Last", "First renamed", "Made here"]);
        assert!(lib.playlists.iter().all(|p| p.id != folder_id), "gone from rekordbox, gone here");
        assert!(lib.playlists.iter().any(|p| p.id == mine), "rekordcraft's own playlist stays");
    }

    #[test]
    fn a_new_playlist_stays_on_top_when_rekordbox_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut lib = Library::open(dir.path()).unwrap();
        let node = |id: &str| RbNode { id: id.into(), name: id.into(), ..Default::default() };
        let read = |ids: &[&str]| RbCollection { playlists: ids.iter().map(|i| node(i)).collect(), ..Default::default() };
        lib.create_node("Older", 0, false);
        lib.sync_rekordbox(&read(&["a", "b"]));
        lib.new_node("Newest", 0, false);
        let names = |lib: &Library| lib.children(0).iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&lib), ["Newest", "a", "b", "Older"]);
        // Not written to rekordbox yet when a playlist is made there.
        lib.sync_rekordbox(&read(&["c", "b", "a"]));
        assert_eq!(names(&lib), ["Newest", "c", "b", "a", "Older"]);
    }

    #[test]
    fn migrates_legacy_xml_folder_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut lib = Library::open(dir.path()).unwrap();
        let old = lib.create_node(IMPORT_FOLDER, 0, true);
        lib.create_node("Old playlist", old, false);
        lib.save().unwrap();
        let file = dir.path().join("library.json");
        let mut json: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        json.as_object_mut().unwrap().remove("xml_folder_migrated");
        std::fs::write(file, serde_json::to_vec(&json).unwrap()).unwrap();

        let mut lib = Library::open(dir.path()).unwrap();
        assert_eq!(lib.rekordbox_import_folder().unwrap().id, old);
        let rb = RbCollection {
            playlists: vec![RbNode { name: "New playlist".into(), ..Default::default() }],
            ..Default::default()
        };
        lib.import_rekordbox(&rb);
        lib.save().unwrap();
        let lib = Library::open(dir.path()).unwrap();
        assert_eq!(lib.children(0).len(), 1);
        let root = lib.rekordbox_import_folder().unwrap();
        assert_eq!(lib.children(root.id)[0].name, "New playlist");
    }

    #[test]
    fn reimports_only_the_xml_owned_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut lib = Library::open(dir.path()).unwrap();
        let user_folder = lib.create_node(IMPORT_FOLDER, 0, true);
        let user_playlist = lib.create_node("My playlist", user_folder, false);
        lib.save().unwrap();
        let mut lib = Library::open(dir.path()).unwrap();
        let mut rb = RbCollection {
            playlists: vec![RbNode { name: "Original import".into(), ..Default::default() }],
            ..Default::default()
        };

        assert_eq!(lib.import_rekordbox(&rb).playlists, 1);
        assert_eq!(lib.children(user_folder)[0].id, user_playlist);
        let roots = lib.children(0);
        assert_eq!(roots.len(), 2);
        let imported = roots.iter().find(|p| p.id != user_folder).unwrap();
        assert_ne!(imported.name, IMPORT_FOLDER);
        let imported_child = lib.children(imported.id)[0].id;
        lib.save().unwrap();

        let mut lib = Library::open(dir.path()).unwrap();
        rb.playlists[0].name = "Updated import".into();
        assert_eq!(lib.import_rekordbox(&rb).playlists, 1);
        assert_eq!(lib.children(user_folder)[0].id, user_playlist);
        let roots = lib.children(0);
        assert_eq!(roots.len(), 2);
        let imported = roots.iter().find(|p| p.id != user_folder).unwrap();
        assert_eq!(lib.children(imported.id)[0].name, "Updated import");
        assert!(!lib.playlists.iter().any(|p| p.id == imported_child));

        rb.playlists.clear();
        assert_eq!(lib.import_rekordbox(&rb).playlists, 0);
        assert_eq!(lib.children(0).iter().map(|p| p.id).collect::<Vec<_>>(), [user_folder]);
        assert_eq!(lib.children(user_folder)[0].id, user_playlist);
    }

    #[test]
    fn writes_xml_that_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("Locked Club - Тест & Co.wav");
        write_wav(&audio, 30);
        let mut lib = Library::open(&dir.path().join("lib")).unwrap();
        let id = lib.import_paths(std::slice::from_ref(&audio))[0];
        {
            let t = lib.track_mut(id).unwrap();
            t.title = "A <b> & \"c\"".into();
            t.rating = 4;
            t.color = 3;
            t.cues = vec![Cue { hot_cue: 2, time_ms: 1500, loop_end_ms: None, comment: "drop".into(), active_loop: false, color: 42 }, Cue { hot_cue: 0, time_ms: 4000, loop_end_ms: Some(6000), comment: String::new(), active_loop: false, color: 0 }];
            t.imported_grid = vec![GridSection { start_ms: 120.0, bpm: 125.0, number: 1 }];
        }
        let folder = lib.create_node("Sets", 0, true);
        let pl = lib.create_node("Friday", folder, false);
        lib.playlist_mut(pl).unwrap().track_ids = vec![id];
        let rb = parse(to_xml(&lib, true).as_bytes()).unwrap();
        assert_eq!(rb.tracks.len(), 1);
        let t = &rb.tracks[0];
        assert_eq!((t.title.as_str(), t.rating, t.color), ("A <b> & \"c\"", 4, 3));
        assert_eq!(t.location, lib.track(id).unwrap().path);
        assert_eq!(t.cues.len(), 2);
        assert_eq!(t.cues.iter().map(|c| c.color).collect::<Vec<_>>(), [0, 42]);
        assert_eq!(t.grid.len(), 1);
        assert_eq!(rb.playlists[0].name, "Sets");
        assert_eq!(rb.playlists[0].children[0].keys, vec![id.to_string()]);
    }
}
