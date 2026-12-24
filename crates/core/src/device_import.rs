//! Import Playlist and Import Folder from a drive: its playlists come into the collection, and
//! so do their tracks the collection does not have, each copied from the drive with the beat
//! grid, waveforms and cues the drive holds for it.
//!
//! [`plan`] says what has to be copied, [`fetch`] copies one track (away from the window's
//! thread), [`add`] puts it into the collection and [`make_lists`] makes the playlists.

use anyhow::{ensure, Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::analysis::Analysis;
use crate::device_update::{current, Infos, Matcher};
use crate::export::{on_device, DeviceManifest, DevicePlaylist, DeviceTrack};
use crate::library::{is_audio, read_tags, Library, Track};

/// What to import from a drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What<'a> {
    /// One playlist, by its place in the manifest.
    Playlist(usize),
    /// A folder of playlists, by its path; the empty path is all of them.
    Folder(&'a [String]),
}

/// A playlist to import.
#[derive(Debug, Clone)]
pub struct ImportList {
    pub list: DevicePlaylist,
    /// Its folders below the imported one.
    pub folder: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ImportPlan {
    pub playlists: Vec<ImportList>,
    /// Tracks of the collection, by the path on the drive.
    pub known: HashMap<String, u32>,
    /// Tracks the collection does not have.
    pub copy: Vec<DeviceTrack>,
    /// The size of their files.
    pub bytes: u64,
}

pub fn plan(lib: &Library, manifest: &DeviceManifest, what: What) -> ImportPlan {
    let mut plan = ImportPlan::default();
    match what {
        What::Playlist(i) => plan.playlists.extend(manifest.playlists.get(i).map(|p| ImportList { list: p.clone(), folder: Vec::new() })),
        What::Folder(path) => {
            for p in manifest.playlists.iter().filter(|p| p.folder.starts_with(path)) {
                plan.playlists.push(ImportList { folder: p.folder[path.len()..].to_vec(), list: p.clone() });
            }
        }
    }
    let on_drive: HashMap<&str, &DeviceTrack> = manifest.tracks.iter().map(|t| (t.device_path.as_str(), t)).collect();
    let matcher = Matcher::new(lib);
    let mut seen = std::collections::HashSet::new();
    for path in plan.playlists.iter().flat_map(|p| &p.list.tracks) {
        let Some(d) = on_drive.get(path.as_str()).filter(|_| seen.insert(path.as_str())) else { continue };
        match matcher.find_any(d) {
            Some(t) => {
                plan.known.insert(path.clone(), t.id);
            }
            None => {
                plan.bytes += d.meta.file_size;
                plan.copy.push((*d).clone());
            }
        }
    }
    plan
}

/// Where a drive's track goes under `folder`: its folders on the drive (artist, album) and name.
fn destination(folder: &Path, device_path: &str) -> Result<PathBuf> {
    let parts: Vec<&str> = device_path.split('/').filter(|p| !p.is_empty()).collect();
    // The path is the drive's word: it must not lead out of the drive or the folder.
    let safe = |p: &&str| !matches!(*p, "." | "..") && !p.contains(['\\', ':']);
    ensure!(parts.iter().all(safe), "not a usable path: {device_path}");
    let parts = parts.strip_prefix(&["Contents"]).unwrap_or(&parts);
    ensure!(!parts.is_empty(), "not a usable path: {device_path}");
    Ok(parts.iter().fold(folder.to_path_buf(), |p, x| p.join(x)))
}

fn same_file(a: &Path, b: &Path) -> bool {
    let len = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
    match (len(a), len(b)) {
        (Some(x), Some(y)) if x == y => crate::export::same_contents(a, b, x),
        _ => false,
    }
}

/// Copy a file into place under a free name; a copy made before is used again.
fn copy_file(from: &Path, dest: &Path) -> Result<PathBuf> {
    let (stem, ext) = (dest.file_stem().unwrap_or_default().to_string_lossy().into_owned(), dest.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default());
    let mut to = dest.to_path_buf();
    let mut n = 2;
    while to.exists() {
        if same_file(from, &to) {
            return Ok(to);
        }
        to = dest.with_file_name(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    let dir = to.parent().context("no folder")?;
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    // Under another name until it is whole: a drive pulled out leaves no half a track.
    let part = dir.join(format!(".{stem}.rekordcraft-part"));
    let copied = std::fs::copy(from, &part).and_then(|_| std::fs::rename(&part, &to));
    if copied.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    copied.with_context(|| format!("copy to {}", to.display()))?;
    Ok(to)
}

/// Copy a track from the drive into `folder` and read what the drive knows about it.
pub fn fetch(device_root: &Path, d: &DeviceTrack, infos: &Infos, folder: &Path) -> Result<(Track, Analysis)> {
    let dest = destination(folder, &d.device_path)?;
    ensure!(is_audio(&dest), "a format rekordcraft does not read");
    let from = on_device(device_root, &d.device_path);
    ensure!(from.is_file(), "not on the drive");
    let path = copy_file(&from, &dest)?;
    let dat = on_device(device_root, &d.analyze_path);
    let read = |ext: &str| if d.analyze_path.is_empty() { Vec::new() } else { std::fs::read(dat.with_extension(ext)).unwrap_or_default() };
    let (dat, ext) = (read("DAT"), read("EXT"));
    let there = current(d, infos, &dat, &ext);
    let (mut a, _) = crate::anlz::read_device(&dat, &ext, &read("2EX"));
    // The file's own tags first: the drive's list lacks some of them (release date, lyricist).
    let tags = read_tags(&path);
    let t = Track {
        path: path.canonicalize().unwrap_or(path),
        title: there.title,
        artist: there.artist,
        album: there.album,
        album_artist: there.album_artist,
        genre: there.genre,
        label: there.label,
        remixer: there.remixer,
        composer: there.composer,
        original_artist: there.original_artist,
        key: there.key,
        comment: there.comment,
        isrc: there.isrc,
        year: there.year,
        track_number: there.track_number,
        disc_number: there.disc_number,
        bpm: there.bpm,
        rating: there.rating,
        color: there.color,
        cues: there.cues,
        duration_s: if tags.duration_s > 0.0 { tags.duration_s } else { there.duration_s },
        sample_rate: if tags.sample_rate > 0 { tags.sample_rate } else { there.sample_rate },
        bit_depth: if tags.bit_depth > 0 { tags.bit_depth } else { there.bit_depth },
        ..tags
    };
    a.duration_s = f64::from(t.duration_s);
    a.sample_rate = t.sample_rate;
    a.bit_depth = t.bit_depth;
    if complete(&a) && crate::analysis::ANALYZE_PHRASE.load(std::sync::atomic::Ordering::Relaxed) {
        a.phrases = crate::phrase::detect(&a);
    }
    Ok((t, a))
}

/// The grid and every waveform are there.
fn complete(a: &Analysis) -> bool {
    !(a.beats.is_empty() || a.preview.is_empty() || a.color_preview.is_empty() || a.detail.is_empty() || a.color_detail.is_empty() || a.three_band.is_empty())
}

/// Put a fetched track into the collection. Returns its id, and whether it is still to be
/// analysed: the drive had no complete analysis (its grid, if any, is kept for then).
pub fn add(lib: &mut Library, mut t: Track, mut a: Analysis) -> Result<(u32, bool)> {
    // The same file may be in the collection under other names.
    if let Some(id) = lib.track_by_path(&t.path) {
        return Ok((id, false));
    }
    let whole = complete(&a);
    t.date_added = chrono::Local::now().format("%Y-%m-%d").to_string();
    if !whole {
        t.imported_grid = a.sections();
    }
    let id = lib.add_track(t);
    lib.refresh_artwork(id);
    if whole {
        lib.save_analysis_result(id, &mut a)?;
        if let Some(t) = lib.track_mut(id) {
            t.rekordbox_grid = true;
        }
    }
    Ok((id, !whole))
}

/// `name`, or one like it that no sibling under `parent` has.
fn free_name(lib: &Library, parent: u32, name: &str, drive: &str) -> String {
    let taken = |n: &str| lib.children(parent).iter().any(|p| p.name == n);
    let mut out = name.to_string();
    let mut n = 1;
    while taken(&out) {
        out = if n == 1 { format!("{name} ({drive})") } else { format!("{name} ({drive}) {n}") };
        n += 1;
    }
    out
}

/// The pictures of the planned playlists, read from the drive.
pub fn pictures(device_root: &Path, playlists: &[ImportList]) -> Vec<Option<Vec<u8>>> {
    // A manifest of a drive rekordbox wrote has none; its newer library does.
    let theirs = crate::onelib::list_artwork(&device_root.join("PIONEER/rekordbox/exportLibrary.db")).map(|[p, _]| p).unwrap_or_default();
    let picture = |p: &DevicePlaylist| {
        let path = p.artwork.as_ref().or_else(|| theirs.get(&(p.folder.clone(), p.name.clone())))?;
        if path.split('/').any(|x| x == "..") {
            return None;
        }
        std::fs::read(on_device(device_root, path)).ok()
    };
    playlists.iter().map(|p| picture(&p.list)).collect()
}

/// Make the planned playlists of the tracks in `ids` (by path on the drive), on top of the
/// tree: a single one by itself, or all of them in a folder named `folder`. Returns the
/// new playlist's or folder's id.
pub fn make_lists(lib: &mut Library, playlists: &[ImportList], pictures: &[Option<Vec<u8>>], folder: Option<&str>, drive: &str, ids: &HashMap<String, u32>) -> u32 {
    let top = folder.map_or(0, |f| {
        let name = free_name(lib, 0, f, drive);
        lib.new_node(&name, 0, true)
    });
    let mut folders: HashMap<Vec<String>, u32> = HashMap::from([(Vec::new(), top)]);
    let mut first = top;
    for (k, p) in playlists.iter().enumerate() {
        for n in 1..=p.folder.len() {
            if !folders.contains_key(&p.folder[..n]) {
                let id = lib.create_node(&p.folder[n - 1], folders[&p.folder[..n - 1]], true);
                folders.insert(p.folder[..n].to_vec(), id);
            }
        }
        let parent = folders[&p.folder];
        let id = if folder.is_some() {
            lib.create_node(&p.list.name, parent, false)
        } else {
            let name = free_name(lib, 0, &p.list.name, drive);
            lib.new_node(&name, 0, false)
        };
        if first == 0 {
            first = id;
        }
        let tracks = p.list.tracks.iter().filter_map(|t| ids.get(t).copied()).filter(|id| lib.track(*id).is_some()).collect();
        if let Some(l) = lib.playlist_mut(id) {
            l.track_ids = tracks;
        }
        if let Some(Some(bytes)) = pictures.get(k) {
            let _ = lib.set_playlist_artwork(id, Some(bytes));
        }
    }
    first
}
