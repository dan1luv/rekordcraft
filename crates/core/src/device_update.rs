//! Update Collection: bring back what a DJ player changed on a drive.
//!
//! Players write the cues, loops and beat grid set on them into the track's analysis files
//! (`ANLZ0000.DAT`/`.EXT`), and the rating, colour and comment into the drive's databases
//! (`export.pdb`, on newer players `exportLibrary.db`). rekordbox's Update Collection takes
//! these over the collection's own.
//!
//! On a drive rekordcraft wrote, the manifest says what each track was exported with, so only
//! what differs from that was changed on a player, and only that is taken: an edit made in the
//! collection since the export is no change of the drive's. Once taken, the manifest says so
//! too, and the same change is not offered twice.
//!
//! A track rekordbox exported has no such record. There the drive is compared with the
//! collection itself; which side is newer is not known, and what the drive simply lacks (no
//! cues, no rating) is never taken for a deletion.

use anyhow::Result;
use std::collections::HashMap;
use std::path::Path;

use crate::analysis::{Beat, GridSection};
use crate::anlz::Cue;
use crate::export::{on_device, DeviceTrack, MANIFEST};
use crate::library::{Library, Track};
use crate::rbsync::{cue_keys, same_grid, CueKey};

/// What the drive holds for one track of the collection; `None` where nothing is to be taken.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrackUpdate {
    pub track_id: u32,
    pub device_path: String,
    pub cues: Option<Vec<Cue>>,
    pub grid: Option<Vec<GridSection>>,
    pub rating: Option<u8>,
    pub color: Option<u8>,
    pub comment: Option<String>,
    /// The mark of the drive's grid, for the manifest.
    grid_mark: Option<u32>,
    /// What the drive's two databases say, for the manifest.
    info: [Option<Info>; 2],
    /// It is known that a player changed this. Otherwise (a drive rekordbox wrote) the drive
    /// and the collection only differ.
    pub changed_on_player: bool,
    /// The same thing was also changed in the collection since the export.
    pub changed_here: bool,
}

impl TrackUpdate {
    fn is_empty(&self) -> bool {
        self.cues.is_none() && self.grid.is_none() && self.rating.is_none() && self.color.is_none() && self.comment.is_none()
    }
}

/// What Update Collection found on a drive.
#[derive(Debug, Clone, Default)]
pub struct DeviceUpdate {
    pub tracks: Vec<TrackUpdate>,
    /// Tracks of the drive that are in the collection.
    pub compared: usize,
    /// Tracks of the drive that are not.
    pub unknown: usize,
    /// Tracks whose analysis files could not be read.
    pub unread: usize,
}

/// A number standing for a beat grid (FNV-1a over its beats).
pub fn grid_mark(beats: &[Beat]) -> u32 {
    let mut h = 0x811c_9dc5u32;
    for b in beats {
        let bytes = b.number.to_be_bytes().into_iter().chain(b.tempo.to_be_bytes()).chain(b.time_ms.to_be_bytes());
        for x in bytes {
            h = (h ^ u32::from(x)).wrapping_mul(0x0100_0193);
        }
    }
    h
}

/// A drive's rating, colour and comment for a track.
pub type Info = (u8, u8, String);

/// The comment as `export.pdb` can hold it.
fn device_comment(c: &str) -> String {
    c.chars().take(256).collect()
}

/// The collection's track a drive's track is: the file it was exported from, else (a drive
/// from rekordbox or another computer) the one with the same title and artist, of the same
/// length, or of the same file size if there are several.
pub(crate) struct Matcher<'a> {
    by_path: HashMap<&'a Path, &'a Track>,
    by_name: HashMap<(String, String), Vec<&'a Track>>,
}

impl<'a> Matcher<'a> {
    pub(crate) fn new(lib: &'a Library) -> Self {
        let mut by_name: HashMap<_, Vec<&Track>> = HashMap::new();
        for t in &lib.tracks {
            by_name.entry(Self::name(t)).or_default().push(t);
        }
        Matcher { by_path: lib.tracks.iter().map(|t| (t.path.as_path(), t)).collect(), by_name }
    }

    fn name(t: &Track) -> (String, String) {
        (t.display_title().trim().to_lowercase(), t.artist.trim().to_lowercase())
    }

    /// Every track it can be, the one of the same file size first.
    fn near(&self, d: &DeviceTrack) -> Vec<&'a Track> {
        let of_name = self.by_name.get(&Self::name(&d.meta)).into_iter().flatten().copied();
        let mut near: Vec<&Track> = of_name.filter(|t| (t.duration_s - d.meta.duration_s).abs() <= 1.5).collect();
        near.sort_by_key(|t| t.file_size != d.meta.file_size);
        near
    }

    /// The track, or one of several copies of it.
    pub(crate) fn find_any(&self, d: &DeviceTrack) -> Option<&'a Track> {
        self.by_path.get(d.source.as_path()).copied().or_else(|| self.near(d).first().copied())
    }

    fn find(&self, d: &DeviceTrack) -> Option<&'a Track> {
        if let Some(t) = self.by_path.get(d.source.as_path()) {
            return Some(t);
        }
        let near = self.near(d);
        if let [one] = near[..] {
            return Some(one);
        }
        let mut same = near.into_iter().filter(|t| t.file_size > 0 && t.file_size == d.meta.file_size);
        same.next().filter(|_| same.next().is_none())
    }
}

/// Where and what a cue is, without its name and colour: what the `PCOB` lists hold.
fn unnamed(cues: &[Cue]) -> Vec<CueKey> {
    let mut k = cue_keys(cues);
    for c in &mut k {
        c.comment.clear();
        c.color = 0;
    }
    k.sort();
    k
}

/// The two databases of a drive: rating, colour and comment by the track's path.
pub struct Infos([HashMap<String, Info>; 2]);

impl Infos {
    pub fn read(device_root: &Path) -> Infos {
        let dir = device_root.join("PIONEER/rekordbox");
        let pdb = std::fs::read(dir.join("export.pdb"))
            .map(|b| crate::pdb::read_tracks(&b).into_iter().map(|t| (t.file_path, (t.rating, t.color, t.comment))).collect())
            .unwrap_or_default();
        Infos([pdb, crate::onelib::track_info(&dir.join("exportLibrary.db")).unwrap_or_default()])
    }

    fn of(&self, device_path: &str) -> [Option<&Info>; 2] {
        self.0.each_ref().map(|m| m.get(device_path))
    }
}

/// A drive's track as it is there now, with what the players changed on it.
pub(crate) fn current(d: &DeviceTrack, infos: &Infos, dat: &[u8], ext: &[u8]) -> Track {
    let mut t = d.meta.clone();
    let mut u = TrackUpdate::default();
    compare_info(&d.meta, d, infos.of(&d.device_path), &mut u);
    t.rating = u.rating.unwrap_or(t.rating);
    t.color = u.color.unwrap_or(t.color);
    t.comment = u.comment.unwrap_or(t.comment);
    if let Some(found) = crate::anlz::read_cues(dat, ext) {
        t.cues = device_cues(found, (!d.from_rekordbox).then_some(&d.meta.cues[..]));
    }
    t
}

/// The drive's cues of a track. An older player changes only the `PCOB` lists, so when the
/// `PCO2` lists are still as exported and those are not, those have the news.
fn device_cues(found: crate::anlz::DeviceCues, exported: Option<&[Cue]>) -> Vec<Cue> {
    let Some(extended) = found.extended else { return found.basic };
    if let Some(base) = exported {
        if cue_keys(&extended) == cue_keys(base) && unnamed(&found.basic) != unnamed(base) {
            let mut cues = found.basic;
            for c in &mut cues {
                if let Some(e) = extended.iter().find(|e| e.hot_cue == c.hot_cue && e.time_ms == c.time_ms) {
                    c.comment = e.comment.clone();
                    c.color = e.color;
                }
            }
            return cues;
        }
    } else if extended.is_empty() {
        return found.basic;
    }
    extended
}

/// Compare a drive with the collection. Reads the drive only. `progress` returns whether to go
/// on.
pub fn compare(lib: &Library, device_root: &Path, mut progress: impl FnMut(usize, usize, &str) -> bool) -> Result<DeviceUpdate> {
    let manifest = crate::export::read_device_library(device_root)?;
    let infos = Infos::read(device_root);
    let matcher = Matcher::new(lib);
    let mut out = DeviceUpdate::default();
    let total = manifest.tracks.len();
    for (i, d) in manifest.tracks.iter().enumerate() {
        anyhow::ensure!(progress(i, total, &d.meta.display_title()), "cancelled");
        let Some(t) = matcher.find(d) else {
            out.unknown += 1;
            continue;
        };
        out.compared += 1;
        let mut u = TrackUpdate { track_id: t.id, device_path: d.device_path.clone(), changed_on_player: !d.from_rekordbox, ..Default::default() };
        if !d.analyze_path.is_empty() {
            let dat = on_device(device_root, &d.analyze_path);
            let read = |ext: &str| std::fs::read(dat.with_extension(ext)).unwrap_or_default();
            let (dat, ext) = (read("DAT"), read("EXT"));
            match crate::anlz::read_cues(&dat, &ext) {
                Some(found) => compare_cues(t, d, found, &mut u),
                None => out.unread += 1,
            }
            if !t.grid_locked {
                compare_grid(lib, t, d, crate::anlz::read_device(&dat, &[], &[]).0, &mut u);
            }
        }
        compare_info(t, d, infos.of(&d.device_path), &mut u);
        if !u.is_empty() {
            out.tracks.push(u);
        }
    }
    Ok(out)
}

fn compare_cues(t: &Track, d: &DeviceTrack, found: crate::anlz::DeviceCues, u: &mut TrackUpdate) {
    let base = (!d.from_rekordbox).then_some(&d.meta.cues[..]);
    let cues = device_cues(found, base);
    let (now, here) = (cue_keys(&cues), cue_keys(&t.cues));
    let changed = base.map_or(!cues.is_empty(), |b| now != cue_keys(b));
    if changed && now != here {
        u.changed_here |= base.is_some_and(|b| here != cue_keys(b));
        u.cues = Some(cues);
    }
}

fn compare_grid(lib: &Library, t: &Track, d: &DeviceTrack, a: crate::analysis::Analysis, u: &mut TrackUpdate) {
    if a.beats.is_empty() {
        return;
    }
    let mark = grid_mark(&a.beats);
    // Unknown whether a player changed it: a manifest from before the marks.
    if !d.from_rekordbox && d.grid.is_none_or(|g| g == mark) {
        return;
    }
    let (now, here) = (a.sections(), lib.load_analysis(t.id).map(|a| a.sections()).unwrap_or_default());
    if !same_grid(&now, &here) {
        u.grid = Some(now);
        u.grid_mark = Some(mark);
    }
}

fn compare_info(t: &Track, d: &DeviceTrack, found: [Option<&Info>; 2], u: &mut TrackUpdate) {
    let exported = (d.meta.rating, d.meta.color, device_comment(&d.meta.comment));
    // What each database said when it was last known to be in step with the manifest.
    let base: [Option<Info>; 2] = std::array::from_fn(|k| {
        let taken = d.taken.as_ref().and_then(|x| x[k].clone());
        (!d.from_rekordbox).then(|| taken.unwrap_or_else(|| exported.clone()))
    });
    let here = (t.rating, t.color, device_comment(&t.comment));
    // Of the two databases, the one a player changed.
    let pick = |get: &dyn Fn(&Info) -> String| -> Option<&Info> {
        let of = found.iter().zip(&base).find_map(|(f, b)| {
            let f = (*f)?;
            let changed = match b {
                Some(b) => get(f) != get(b),
                None => !matches!(get(f).as_str(), "" | "0"),
            };
            changed.then_some(f)
        })?;
        (get(of) != get(&here)).then_some(of)
    };
    let rating = pick(&|i| i.0.to_string());
    let color = pick(&|i| i.1.to_string());
    let comment = pick(&|i| device_comment(&i.2));
    if !d.from_rekordbox {
        u.changed_here |= (rating.is_some() && here.0 != exported.0) || (color.is_some() && here.1 != exported.1) || (comment.is_some() && here.2 != exported.2);
    }
    u.rating = rating.map(|i| i.0);
    u.color = color.map(|i| i.1);
    u.comment = comment.map(|i| i.2.clone());
    u.info = found.map(|f| f.cloned());
}

/// Put updates into the collection; the caller saves it. Returns the tracks changed.
pub fn apply(lib: &mut Library, updates: &[TrackUpdate]) -> Vec<u32> {
    let mut ids = Vec::new();
    for u in updates {
        let Some(t) = lib.track_mut(u.track_id) else { continue };
        if let Some(c) = &u.cues {
            t.cues = c.clone();
        }
        if let Some(r) = u.rating {
            t.rating = r;
        }
        if let Some(c) = u.color {
            t.color = c;
        }
        if let Some(c) = &u.comment {
            t.comment = c.clone();
        }
        if let Some(g) = u.grid.as_ref().filter(|_| !t.grid_locked) {
            // Waits there for the analysis, if the track has none yet.
            t.imported_grid = g.clone();
            lib.apply_imported_grid(u.track_id);
        }
        ids.push(u.track_id);
    }
    ids
}

/// Note on the drive what was taken from it, so that it is not offered again. A drive without
/// rekordcraft's manifest is left as it is.
pub fn mark_taken(device_root: &Path, updates: &[TrackUpdate]) -> Result<()> {
    let _lock = crate::device_settings::write_lock(device_root);
    if !crate::export::has_manifest(device_root) {
        return Ok(());
    }
    let mut m = crate::export::read_device_library(device_root)?;
    if m.settings_only {
        return Ok(());
    }
    let mut at: HashMap<String, usize> = m.tracks.iter().enumerate().map(|(i, t)| (t.device_path.clone(), i)).collect();
    for u in updates {
        let Some(d) = at.remove(&u.device_path).map(|i| &mut m.tracks[i]) else { continue };
        if let Some(c) = &u.cues {
            d.meta.cues = c.clone();
        }
        if let Some(r) = u.rating {
            d.meta.rating = r;
        }
        if let Some(c) = u.color {
            d.meta.color = c;
        }
        if let Some(c) = &u.comment {
            d.meta.comment = c.clone();
        }
        if u.grid_mark.is_some() {
            d.grid = u.grid_mark;
        }
        if u.rating.is_some() || u.color.is_some() || u.comment.is_some() {
            d.taken = Some(u.info.clone());
        }
    }
    crate::export::write_atomic(&device_root.join(MANIFEST), &serde_json::to_vec_pretty(&m)?)
}
