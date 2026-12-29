//! Export to a USB device: copy audio, write ANLZ files and `export.pdb`.
//!
//! The device keeps a manifest (`PIONEER/rekordcraft.json`) so that later exports add to what is
//! already on the stick instead of replacing it, like rekordbox does.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::analysis::{analyze_file, Analysis};
use crate::anlz::{anlz_dir, build_2ex, build_dat, build_ext};
use crate::library::{Library, Track};
use crate::pdb::{BankNode, BankPoint, Database, ExtDatabase, PlaylistNode, TagCategoryRow, TrackRow};

pub(crate) const MANIFEST: &str = "PIONEER/rekordcraft.json";
/// The drive's main database.
pub(crate) const PDB: &str = "PIONEER/rekordbox/export.pdb";
/// The manifest's name before the project was renamed; drives exported then still carry it.
pub const OLD_MANIFEST: &str = "PIONEER/rekordrs.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceTrack {
    /// Path on the device, `/Contents/...`.
    pub device_path: String,
    pub source: PathBuf,
    pub meta: Track,
    pub bpm: f32,
    pub analyze_path: String,
    /// Small cover on the device (`/PIONEER/Artwork/00001/a….jpg`).
    #[serde(default)]
    pub artwork: Option<String>,
    /// Read from a library rekordbox wrote; Sync never removes it.
    #[serde(default)]
    pub from_rekordbox: bool,
    /// The beat grid as exported ([`crate::device_update::grid_mark`]): a different one on the
    /// drive was set on a player. Manifests written before Update Collection have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<u32>,
    /// Rating, colour and comment in `export.pdb` and `exportLibrary.db` when Update Collection
    /// last took them: a player changes one of the two, the other keeps the old ones until
    /// the next export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken: Option<[Option<crate::device_update::Info>; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevicePlaylist {
    /// Enclosing folders, outermost first.
    #[serde(default)]
    pub folder: Vec<String>,
    pub name: String,
    /// Device paths, in order.
    pub tracks: Vec<String>,
    /// Read from a library rekordbox wrote; Sync never removes it.
    #[serde(default)]
    pub from_rekordbox: bool,
    /// Its picture on the device, as a track's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<String>,
}

/// A Hot Cue Bank List on a device: each slot is a cue on a track (by device path).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceBank {
    /// Enclosing folders, outermost first.
    #[serde(default)]
    pub folder: Vec<String>,
    pub name: String,
    pub entries: Vec<DeviceBankEntry>,
    /// Read from a library rekordbox wrote; Sync never removes it.
    #[serde(default)]
    pub from_rekordbox: bool,
    /// Its picture on the device, as a track's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceBankEntry {
    /// The pad, 1–8 for A–H; 0 in older manifests, where the place in the list says it.
    #[serde(default)]
    pub slot: u32,
    pub track: String,
    pub time_ms: u32,
    #[serde(default)]
    pub loop_end_ms: Option<u32>,
}

impl DeviceBankEntry {
    /// Its pad (1–8), being the `i`th of its list.
    fn pad(&self, i: usize) -> u32 {
        if self.slot == 0 { i as u32 + 1 } else { self.slot }
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct DeviceManifest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<crate::device_settings::DeviceSettings>,
    /// Saving preferences alone does not adopt a rekordbox library.
    #[serde(default)]
    pub settings_only: bool,
    pub tracks: Vec<DeviceTrack>,
    pub playlists: Vec<DevicePlaylist>,
    /// My Tag categories at the time of the last export.
    #[serde(default)]
    pub my_tags: Vec<crate::library::TagCategory>,
    /// History recorded by the players, kept across exports (device paths in play order).
    #[serde(default)]
    pub history: Vec<DeviceHistory>,
    #[serde(default)]
    pub hot_cue_banks: Vec<DeviceBank>,
    /// Key notation of the last export (see `ExportRequest::camelot_keys`).
    #[serde(default)]
    pub camelot_keys: bool,
}

/// What rekordbox's Preferences › DJ System › General sets on the players, written into the
/// drive's `DEVSETTING.DAT` and `MYSETTING2.DAT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerSettings {
    /// 0 BLUE, 1 RGB, 2 3Band.
    pub waveform_color: u8,
    /// Waveform current position at the left (otherwise centred).
    pub waveform_left: bool,
    /// Keys as `8A` rather than `Am`.
    pub key_alphanumeric: bool,
    /// Phrase divisions under the waveform (otherwise the time scale).
    pub divisions_phrase: bool,
}

impl Default for PlayerSettings {
    fn default() -> Self {
        PlayerSettings { waveform_color: 1, waveform_left: false, key_alphanumeric: false, divisions_phrase: true }
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct DeviceHistory {
    pub name: String,
    pub tracks: Vec<String>,
}

impl DeviceManifest {
    pub fn load(device_root: &Path) -> DeviceManifest {
        Self::read(device_root).ok().flatten().unwrap_or_default()
    }

    // Only a missing file permits falling back to an older library.
    pub(crate) fn read(device_root: &Path) -> Result<Option<Self>> {
        for name in [MANIFEST, OLD_MANIFEST] {
            let path = device_root.join(name);
            let bytes = match std::fs::read(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                result => result.with_context(|| format!("Cannot read {}", path.display()))?,
            };
            let manifest = serde_json::from_slice(&bytes).with_context(|| format!("Invalid {}", path.display()))?;
            return Ok(Some(manifest));
        }
        Ok(None)
    }
}

/// What to put on the device.
#[derive(Debug, Clone, Default)]
pub struct ExportRequest {
    pub track_ids: Vec<u32>,
    pub playlist_ids: Vec<u32>,
    /// Hot Cue Bank Lists, with the tracks their slots use.
    pub bank_ids: Vec<u32>,
    /// Key names on the drive in Camelot notation (`8A`), as rekordbox does when its key
    /// display is set to alphanumeric; otherwise classic (`Am`). Players show the name as is.
    pub camelot_keys: bool,
    /// The players' display settings to put on the drive (Preferences › DJ System); None
    /// leaves the drive's setting files as they are.
    pub player_settings: Option<PlayerSettings>,
    /// DJ System defaults for new media only.
    pub device_template: Option<crate::device_settings::DeviceSettings>,
    /// Set to stop: see [`ExportReport::cancelled`].
    pub cancel: Option<Arc<AtomicBool>>,
}

#[derive(Debug, Clone, Default)]
pub struct ExportReport {
    pub exported: usize,
    pub copied: usize,
    pub device_tracks: usize,
    pub errors: Vec<String>,
    /// It was stopped: the tracks copied until then are on the drive, its playlists and bank
    /// lists are as before, and a sync has removed nothing.
    pub cancelled: bool,
    /// What reading the drive back found.
    pub check: DeviceCheck,
}

/// The result of reading a drive back and comparing it with what was exported.
#[derive(Debug, Clone, Default)]
pub struct DeviceCheck {
    pub tracks: usize,
    pub playlists: usize,
    pub banks: usize,
    pub problems: Vec<String>,
}

impl DeviceCheck {
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }
}

/// Characters FAT32/exFAT do not allow in names.
pub fn sanitize(s: &str, fallback: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if "\\/:*?\"<>|".contains(c) || c.is_control() { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_end_matches('.').trim().to_string();
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned.chars().take(100).collect()
    }
}

/// rekordbox keeps every name on the device to 48 characters: folders are cut, files lose
/// the end of their name before the extension.
const NAME_MAX: usize = 48;

fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

fn device_path_for(t: &Track) -> String {
    let artist = cut(&sanitize(&t.artist, "UnknownArtist"), NAME_MAX);
    let album = cut(&sanitize(&t.album, "UnknownAlbum"), NAME_MAX);
    let file = sanitize(&t.path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default(), "track");
    let file = match file.rfind('.').filter(|&i| i > 0) {
        Some(i) => {
            let ext = &file[i..];
            format!("{}{ext}", cut(&file[..i], NAME_MAX.saturating_sub(ext.chars().count())))
        }
        None => cut(&file, NAME_MAX),
    };
    format!("/Contents/{artist}/{album}/{file}")
}

pub(crate) fn on_device(root: &Path, device_path: &str) -> PathBuf {
    root.join(device_path.trim_start_matches('/'))
}

pub fn export_to_device(
    lib: &Library,
    device_root: &Path,
    req: &ExportRequest,
    progress: impl FnMut(usize, usize, &str),
) -> Result<ExportReport> {
    export_into(lib, device_root, read_device_library(device_root)?, req, None, progress)
}

/// What [`sync_device`] would do to a drive.
#[derive(Debug, Clone, Default)]
pub struct SyncPlan {
    /// Collection playlists brought up to date on the drive (new tracks copied, order and
    /// removals followed).
    pub playlist_ids: Vec<u32>,
    /// Playlists on the drive (folder, name) that are no longer in the collection.
    pub remove_playlists: Vec<(Vec<String>, String)>,
    /// Tracks on the drive (device paths) that no synced playlist, hot cue bank or loose
    /// export still needs; their files are deleted.
    pub remove_tracks: Vec<String>,
    /// Tracks of the synced playlists not on the drive yet.
    pub new_tracks: usize,
    /// Set to stop: see [`ExportReport::cancelled`].
    pub cancel: Option<Arc<AtomicBool>>,
}

impl SyncPlan {
    pub fn is_empty(&self) -> bool {
        self.playlist_ids.is_empty() && self.remove_playlists.is_empty() && self.remove_tracks.is_empty()
    }
}

/// Plan a sync of a drive with the collection: every playlist on the drive that is still in
/// the collection (same folder path and name), plus `add` (playlists or folders), is brought
/// up to date; playlists gone from the collection are removed, and so are the tracks only
/// they needed. Tracks exported on their own (in no playlist on the drive) stay while they
/// are in the collection.
pub fn sync_plan(lib: &Library, device_root: &Path, add: &[u32]) -> SyncPlan {
    let manifest = device_library(device_root);
    let key = |id: u32| lib.playlists.iter().find(|p| p.id == id).map(|p| (lib.folder_path(id), p.name.clone()));
    let lists: Vec<(u32, (Vec<String>, String))> =
        lib.playlists.iter().filter(|p| !p.is_folder).filter_map(|p| Some((p.id, key(p.id)?))).collect();
    let mut plan = SyncPlan::default();
    for dp in &manifest.playlists {
        if dp.from_rekordbox {
            continue;
        }
        match lists.iter().find(|(_, k)| k.0 == dp.folder && k.1 == dp.name) {
            Some((id, _)) => plan.playlist_ids.push(*id),
            None => plan.remove_playlists.push((dp.folder.clone(), dp.name.clone())),
        }
    }
    for id in add.iter().flat_map(|id| lib.playlists_under(*id)) {
        let Some((_, (folder, name))) = lists.iter().find(|(pid, _)| *pid == id) else { continue };
        if !protected_playlist(&manifest, folder, name) && !plan.playlist_ids.contains(&id) {
            plan.playlist_ids.push(id);
        }
    }
    let on_drive: HashMap<&Path, &str> = manifest.tracks.iter().map(|t| (t.source.as_path(), t.device_path.as_str())).collect();
    let in_lists: HashSet<&str> = manifest.playlists.iter().flat_map(|p| p.tracks.iter().map(String::as_str)).collect();
    let in_banks: HashSet<&str> = manifest.hot_cue_banks.iter().flat_map(|b| b.entries.iter().map(|e| e.track.as_str())).collect();
    let in_collection: HashSet<&Path> = lib.tracks.iter().map(|t| t.path.as_path()).collect();
    let mut keep: HashSet<&str> = HashSet::new();
    let mut new: HashSet<&Path> = HashSet::new();
    for id in &plan.playlist_ids {
        let Some(p) = lib.playlists.iter().find(|p| p.id == *id) else { continue };
        for t in p.track_ids.iter().filter_map(|t| lib.track(*t)) {
            match on_drive.get(t.path.as_path()) {
                Some(d) => {
                    keep.insert(d);
                }
                None => {
                    new.insert(&t.path);
                }
            }
        }
    }
    for t in &manifest.tracks {
        let loose = !in_lists.contains(t.device_path.as_str());
        if t.from_rekordbox || in_banks.contains(t.device_path.as_str()) || (loose && in_collection.contains(t.source.as_path())) {
            keep.insert(&t.device_path);
        }
    }
    plan.remove_tracks = manifest.tracks.iter().filter(|t| !keep.contains(t.device_path.as_str())).map(|t| t.device_path.clone()).collect();
    plan.new_tracks = new.len();
    plan
}

fn protected_playlist(manifest: &DeviceManifest, folder: &[String], name: &str) -> bool {
    manifest.playlists.iter().any(|p| p.from_rekordbox && p.folder == folder && p.name == name)
}

/// Carry out a [`SyncPlan`], keeping old files until the new library is written.
pub fn sync_device(
    lib: &Library,
    device_root: &Path,
    plan: &SyncPlan,
    camelot_keys: bool,
    progress: impl FnMut(usize, usize, &str),
) -> Result<ExportReport> {
    let manifest = read_device_library(device_root)?;
    let req = ExportRequest { playlist_ids: plan.playlist_ids.clone(), camelot_keys, cancel: plan.cancel.clone(), ..Default::default() };
    export_into(lib, device_root, manifest, &req, Some(plan), progress)
}

fn export_into(
    lib: &Library,
    device_root: &Path,
    mut manifest: DeviceManifest,
    req: &ExportRequest,
    sync: Option<&SyncPlan>,
    mut progress: impl FnMut(usize, usize, &str),
) -> Result<ExportReport> {
    std::fs::create_dir_all(device_root)?;
    let _lock = crate::device_settings::write_lock(device_root);
    // A settings file another program wrote in a shape we do not know is left alone; the
    // export itself goes on.
    let mut settings_warning = None;
    manifest.settings = match crate::device_settings::DeviceSettings::load_with_template(device_root, req.player_settings.as_ref(), req.device_template.as_ref()) {
        Ok(s) => Some(s),
        Err(e) => {
            settings_warning = Some(format!("Device settings left as they are: {e:#}"));
            None
        }
    };
    manifest.my_tags = lib.my_tags.clone();
    manifest.camelot_keys = req.camelot_keys;
    let mut report = ExportReport::default();

    // Folders stand for every playlist inside them.
    let playlist_ids: Vec<u32> = req.playlist_ids.iter().flat_map(|id| lib.playlists_under(*id)).collect();
    // A direct export or a stale sync plan must respect the same protection.
    for &id in &playlist_ids {
        if let Some(p) = lib.playlists.iter().find(|p| p.id == id) {
            anyhow::ensure!(
                !protected_playlist(&manifest, &lib.folder_path(id), &p.name),
                "A rekordbox playlist named '{}' already exists in this folder. Rename the local playlist before exporting.",
                p.name
            );
        }
    }
    // Everything to export: selected tracks plus the tracks of selected playlists.
    let mut ids: Vec<u32> = req.track_ids.clone();
    for pid in &playlist_ids {
        if let Some(p) = lib.playlists.iter().find(|p| p.id == *pid) {
            ids.extend(&p.track_ids);
        }
    }
    let banks: Vec<&crate::library::HotCueBank> = lib.hot_cue_banks.iter().filter(|b| !b.is_folder && req.bank_ids.contains(&b.id)).collect();
    for b in &banks {
        ids.extend(b.entries.iter().map(|e| e.track_id));
    }
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(*id));

    let mut source_to_device: HashMap<PathBuf, String> = manifest
        .tracks
        .iter()
        .map(|t| (t.source.clone(), t.device_path.clone()))
        .collect();

    let mut exported_tracks = HashSet::new();
    let total = ids.len();
    for (i, id) in ids.iter().enumerate() {
        if req.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
            report.cancelled = true;
            break;
        }
        let Some(track) = lib.track(*id) else {
            report.errors.push(format!("track {id} is missing from the collection"));
            continue;
        };
        progress(i, total, &track.display_title());
        match export_track(lib, device_root, track, &mut manifest, &mut source_to_device) {
            Ok(copied) => {
                exported_tracks.insert(*id);
                report.exported += 1;
                if copied {
                    report.copied += 1;
                }
            }
            Err(e) => report.errors.push(format!("{}: {e:#}", track.path.display())),
        }
    }

    for pid in playlist_ids.iter().filter(|_| !report.cancelled) {
        let Some(p) = lib.playlists.iter().find(|p| p.id == *pid) else { continue };
        let folder = lib.folder_path(*pid);
        // The source map also contains earlier exports, even when this export failed.
        let mut tracks = Vec::new();
        for id in &p.track_ids {
            let track = lib.track(*id);
            if let Some(path) = track.filter(|_| exported_tracks.contains(id)).and_then(|t| source_to_device.get(&t.path)) {
                tracks.push(path.clone());
            } else {
                let name = track.map_or_else(|| format!("track {id}"), |t| t.path.display().to_string());
                report.errors.push(format!("Playlist '{}': skipped {name}", p.name));
            }
        }
        manifest.playlists.retain(|x| !(x.name == p.name && x.folder == folder));
        manifest.playlists.push(DevicePlaylist {
            folder,
            name: p.name.clone(),
            tracks,
            from_rekordbox: false,
            artwork: export_list_artwork(device_root, &lib.playlist_artwork_path(*pid)),
        });
    }

    for b in banks.into_iter().filter(|_| !report.cancelled) {
        let entries = b
            .entries
            .iter()
            .filter_map(|e| {
                let t = lib.track(e.track_id)?;
                Some(DeviceBankEntry { slot: e.slot, track: source_to_device.get(&t.path)?.clone(), time_ms: e.time_ms, loop_end_ms: e.loop_end_ms })
            })
            .collect();
        let folder = lib.bank_folder_path(b.id);
        manifest.hot_cue_banks.retain(|x| !(x.name == b.name && x.folder == folder));
        manifest.hot_cue_banks.push(DeviceBank {
            folder,
            name: b.name.clone(),
            entries,
            from_rekordbox: false,
            artwork: export_list_artwork(device_root, &lib.bank_artwork_path(b.id)),
        });
    }

    // Reserve old paths until incoming tracks have their own files.
    let removed = if let Some(plan) = sync.filter(|_| !report.cancelled) {
        if let Some(error) = report.errors.first() {
            anyhow::bail!("Sync stopped before removing tracks: {error}");
        }
        let gone = plan.remove_tracks.iter().cloned().collect();
        remove_inner(&mut manifest, &gone, &plan.remove_playlists)
    } else {
        Vec::new()
    };
    progress(total, total, "Writing export.pdb");
    write_device(device_root, &mut manifest)?;
    report.errors.extend(settings_warning);
    report.device_tracks = manifest.tracks.len();
    progress(total, total, "Checking the drive");
    report.check = check_device(device_root, &manifest);
    if report.check.ok() {
        delete_removed_files(device_root, removed);
    }
    Ok(report)
}

/// History the players recorded in the device's current `export.pdb`.
fn history_on_device(device_root: &Path) -> Option<Vec<DeviceHistory>> {
    let bytes = std::fs::read(device_root.join("PIONEER/rekordbox/export.pdb")).ok()?;
    Some(
        crate::pdb::read_history(&bytes)
            .into_iter()
            .map(|(name, tracks)| DeviceHistory { name, tracks })
            .collect(),
    )
}

/// History playlists on a device, with each entry mapped back to the source file it was
/// exported from (entries whose source is unknown are dropped).
pub fn device_history(device_root: &Path) -> Vec<(String, Vec<PathBuf>)> {
    let manifest = device_library(device_root);
    let source: HashMap<&str, &PathBuf> = manifest.tracks.iter().map(|t| (t.device_path.as_str(), &t.source)).collect();
    history_on_device(device_root)
        .unwrap_or_default()
        .into_iter()
        .map(|h| (h.name, h.tracks.iter().filter_map(|p| source.get(p.as_str()).map(|s| (*s).clone())).collect()))
        .collect()
}

/// True when rekordcraft wrote the drive's library (its manifest is there).
pub(crate) fn has_manifest(device_root: &Path) -> bool {
    device_root.join(MANIFEST).exists() || device_root.join(OLD_MANIFEST).exists()
}

/// What a drive holds, for browsing: rekordcraft's manifest, or, on a drive rekordbox wrote,
/// the tracks and playlists read from its `export.pdb` (each track's source is its file on
/// the drive).
pub fn device_library(device_root: &Path) -> DeviceManifest {
    read_device_library(device_root).unwrap_or_default()
}

// Mutations must never replace a library that could not be read.
pub(crate) fn read_device_library(device_root: &Path) -> Result<DeviceManifest> {
    let saved = DeviceManifest::read(device_root)?.unwrap_or_default();
    if !saved.settings_only && has_manifest(device_root) {
        return Ok(saved);
    }
    let bytes = match std::fs::read(device_root.join(PDB)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(saved),
        result => result.context("Cannot read export.pdb")?,
    };
    let contents = crate::pdb::read_contents(&bytes);
    let tracks = crate::pdb::read_tracks(&bytes).into_iter().map(|t| rekordbox_track(device_root, t)).collect();
    let path_of = |id: &u32| contents.tracks.get(id).cloned();
    let playlists = contents
        .playlists
        .iter()
        .filter(|p| !p.2)
        .map(|p| DevicePlaylist {
            folder: contents.folder_path(p.1),
            name: p.3.clone(),
            tracks: p.4.iter().filter_map(path_of).collect(),
            from_rekordbox: true,
            artwork: None,
        })
        .collect();
    let hot_cue_banks = contents
        .banks
        .iter()
        .map(|b| DeviceBank {
            folder: b.folder.clone(),
            name: b.name.clone(),
            entries: b
                .slots
                .iter()
                .filter_map(|(slot, id, in_ms, out_ms)| {
                    Some(DeviceBankEntry {
                        slot: *slot,
                        track: path_of(id)?,
                        time_ms: *in_ms,
                        loop_end_ms: *out_ms,
                    })
                })
                .collect(),
            from_rekordbox: true,
            artwork: None,
        })
        .collect();
    Ok(DeviceManifest { tracks, playlists, hot_cue_banks, ..saved })
}

/// A track row of a library rekordbox wrote, as a manifest entry; its source is its file on
/// the drive.
fn rekordbox_track(device_root: &Path, t: crate::pdb::TrackInfo) -> DeviceTrack {
    let source = on_device(device_root, &t.file_path);
    let meta = Track {
        path: source.clone(),
        title: t.title,
        artist: t.artist,
        album: t.album,
        album_artist: t.album_artist,
        genre: t.genre,
        label: t.label,
        remixer: t.remixer,
        composer: t.composer,
        original_artist: t.original_artist,
        key: t.key,
        comment: t.comment,
        isrc: t.isrc,
        year: t.year,
        track_number: t.track_number,
        disc_number: t.disc_number,
        bpm: t.bpm,
        duration_s: f32::from(t.duration_s),
        sample_rate: t.sample_rate,
        bit_depth: t.sample_depth,
        bitrate: t.bitrate,
        file_size: u64::from(t.file_size),
        rating: t.rating,
        color: t.color,
        date_added: t.date_added,
        ..Default::default()
    };
    DeviceTrack {
        source,
        meta,
        bpm: t.bpm,
        device_path: t.file_path,
        analyze_path: t.analyze_path,
        artwork: (!t.artwork.is_empty()).then_some(t.artwork),
        from_rekordbox: true,
        grid: None,
        taken: None,
    }
}

/// Player settings files rekordbox puts on every drive (as rekordbox 7.3 writes them with
/// its default preferences). Written only when the drive has none, so settings saved from
/// rekordbox or a player stay.
pub(crate) const SETTINGS_FILES: [(&str, &[u8]); 4] = [
    ("DEVSETTING.DAT", include_bytes!("../assets/pioneer/DEVSETTING.DAT")),
    ("DJMMYSETTING.DAT", include_bytes!("../assets/pioneer/DJMMYSETTING.DAT")),
    ("MYSETTING.DAT", include_bytes!("../assets/pioneer/MYSETTING.DAT")),
    ("MYSETTING2.DAT", include_bytes!("../assets/pioneer/MYSETTING2.DAT")),
];

/// CRC-16/XMODEM, the checksum of the setting files.
pub(crate) fn crc16_xmodem(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    crc
}

/// Explicitly copy the four global display preferences.
pub fn write_player_settings(device_root: &Path, ps: &PlayerSettings) -> Result<()> {
    let mut settings = crate::device_settings::DeviceSettings::load(device_root, None)?;
    settings.apply_defaults(ps);
    settings.write_dat(device_root)
}

/// Publish a library and carry forward history added by players.
fn write_device(device_root: &Path, manifest: &mut DeviceManifest) -> Result<()> {
    if (manifest.settings_only || !has_manifest(device_root)) && device_root.join(PDB).exists() {
        backup_rekordbox_databases(device_root)?;
        // The lists' pictures are in no other file of the drive (an older drive has none).
        if let Ok([pictures, banks]) = crate::onelib::list_artwork(&device_root.join("PIONEER/rekordbox/exportLibrary.db")) {
            for p in manifest.playlists.iter_mut().filter(|p| p.from_rekordbox) {
                p.artwork = pictures.get(&(p.folder.clone(), p.name.clone())).cloned();
            }
            for b in manifest.hot_cue_banks.iter_mut().filter(|b| b.from_rekordbox) {
                b.artwork = banks.get(&(b.folder.clone(), b.name.clone())).cloned();
            }
        }
    }
    manifest.settings_only = false;
    if manifest.settings.is_none() {
        manifest.settings = crate::device_settings::DeviceSettings::load(device_root, None).ok();
    }
    if let Some(h) = history_on_device(device_root) {
        manifest.history = h;
    }
    // The audio and analysis files the databases point at go to the drive first.
    crate::durable::sync_all_files();
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    // Both databases are written anew from the manifest.
    for t in &mut manifest.tracks {
        t.taken = None;
    }
    let db = build_database(manifest, &today);
    let ext = build_ext_database(manifest);
    let pdb_dir = device_root.join("PIONEER/rekordbox");
    std::fs::create_dir_all(&pdb_dir)?;
    let mut pdb = db.to_bytes();
    let menu = manifest.settings.as_ref().map(|s| s.menu.clone()).unwrap_or_default();
    menu.patch(&mut pdb)?;
    if let Some(settings) = &manifest.settings {
        settings.write_dat(device_root)?;
    }
    write_atomic(&pdb_dir.join("export.pdb"), &pdb)?;
    write_atomic(&pdb_dir.join("exportExt.pdb"), &ext.to_bytes())?;
    // Newer players (CDJ-3000X, XDJ-AZ, OPUS-QUAD…) read this library instead of export.pdb.
    let library = crate::onelib::build_with_menu(&db, &ext, &menu)?;
    crate::onelib::write(&pdb_dir.join("exportLibrary.db"), &library)?;
    crate::onelib::write(&pdb_dir.join("exportSyncCore.db"), &library)?;
    write_atomic(&device_root.join(MANIFEST), &serde_json::to_vec_pretty(manifest)?)?;
    let _ = std::fs::remove_file(device_root.join(OLD_MANIFEST));
    remove_apple_double(&device_root.join("Contents"));
    remove_apple_double(&device_root.join("PIONEER"));
    Ok(())
}

/// Copy the databases of a library rekordbox wrote into `PIONEER/rekordbox/backup-<time>/`,
/// before rekordcraft first writes over them. A failed copy stops the write.
fn backup_rekordbox_databases(device_root: &Path) -> Result<()> {
    let dir = device_root.join("PIONEER/rekordbox");
    let stamp = chrono::Local::now().format("%Y-%m-%d %H-%M-%S");
    let dest = dir.join(format!("backup-{stamp}"));
    std::fs::create_dir_all(&dest).context("create backup folder")?;
    for f in ["export.pdb", "exportExt.pdb", "exportLibrary.db", "exportSyncCore.db"] {
        let p = dir.join(f);
        if p.exists() {
            std::fs::copy(&p, dest.join(f)).with_context(|| format!("back up {f}"))?;
        }
    }
    Ok(())
}

/// Delete the `._name` files macOS leaves next to files on exFAT/FAT drives to hold their
/// extended attributes (e.g. `com.apple.provenance`). rekordbox's drives have none, and players
/// browsing by folder list them as tracks that cannot be played.
fn remove_apple_double(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            remove_apple_double(&e.path());
        } else if ft.is_file() && e.file_name().to_string_lossy().starts_with("._") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Remove tracks (by device path) and playlists (by folder + name) from a device, deleting the
/// audio and analysis files of removed tracks.
pub fn remove_from_device(
    device_root: &Path,
    tracks: &std::collections::HashSet<String>,
    playlists: &[(Vec<String>, String)],
) -> Result<DeviceManifest> {
    let mut manifest = read_device_library(device_root)?;
    let removed = remove_inner(&mut manifest, tracks, playlists);
    write_device(device_root, &mut manifest)?;
    delete_removed_files(device_root, removed);
    Ok(manifest)
}

/// Return the files to retire only after the new databases are in place.
fn remove_inner(
    manifest: &mut DeviceManifest,
    tracks: &std::collections::HashSet<String>,
    playlists: &[(Vec<String>, String)],
) -> Vec<DeviceTrack> {
    manifest.playlists.retain(|p| !playlists.iter().any(|(f, n)| *f == p.folder && *n == p.name));
    for p in &mut manifest.playlists {
        p.tracks.retain(|t| !tracks.contains(t));
    }
    let (gone, kept): (Vec<DeviceTrack>, Vec<DeviceTrack>) =
        manifest.tracks.drain(..).partition(|t| tracks.contains(&t.device_path));
    manifest.tracks = kept;
    gone
}

fn delete_removed_files(device_root: &Path, gone: Vec<DeviceTrack>) {
    for t in gone {
        let _ = std::fs::remove_file(on_device(device_root, &t.device_path));
        remove_analysis(device_root, &t.analyze_path);
        // Remove now-empty album/artist folders.
        let mut dir = on_device(device_root, &t.device_path);
        while dir.pop() && dir.starts_with(device_root.join("Contents")) && dir != device_root.join("Contents") {
            if std::fs::remove_dir(&dir).is_err() {
                break;
            }
        }
    }
}

/// Unmount a device: `diskutil eject` on macOS. Windows: safe removal through the Plug and
/// Play manager ([`crate::windrive::eject`]), else the shell's Eject.
pub fn eject_device(device_root: &Path) -> Result<()> {
    #[cfg(not(windows))]
    let out = std::process::Command::new("diskutil").arg("eject").arg(device_root).output()?;
    #[cfg(windows)]
    if crate::windrive::eject(device_root)? {
        return Ok(());
    }
    #[cfg(windows)]
    let out = {
        use std::os::windows::process::CommandExt;
        // `E:\` → `E:`; Namespace(17) is "This PC".
        let drive = device_root.to_string_lossy().trim_end_matches(['\\', '/']).replace('\'', "");
        let script = format!("(New-Object -ComObject Shell.Application).Namespace(17).ParseName('{drive}').InvokeVerb('Eject')");
        std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).creation_flags(0x0800_0000).output()?
    };
    if !out.status.success() {
        anyhow::bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

fn fnv(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(*b)).wrapping_mul(0x0100_0193))
}

/// Copy a track's cover to the device.
fn export_artwork(lib: &Library, root: &Path, track: &Track) -> Option<String> {
    if !track.has_artwork {
        return None;
    }
    let big = std::fs::read(lib.artwork_path(track.id)).ok()?;
    export_picture(root, &big, crate::artwork::thumbnail_jpeg)
}

/// Copy a playlist's or bank list's picture to the device, whole on a black square.
fn export_list_artwork(root: &Path, picture: &Path) -> Option<String> {
    let picture = std::fs::read(picture).ok()?;
    export_picture(root, &crate::artwork::boxed_jpeg(&picture, 240).ok()?, crate::artwork::boxed_jpeg)
}

/// Write a picture (240 px) to the device: `a{hash}.jpg` (80 px) and `a{hash}_m.jpg` (240 px).
fn export_picture(root: &Path, big: &[u8], smaller: fn(&[u8], u32) -> Result<Vec<u8>>) -> Option<String> {
    let name = format!("a{:08x}", fnv(big));
    let rel = format!("PIONEER/Artwork/00001/{name}.jpg");
    let dir = root.join("PIONEER/Artwork/00001");
    std::fs::create_dir_all(&dir).ok()?;
    if !root.join(&rel).exists() {
        let small = smaller(big, 80).ok()?;
        std::fs::write(root.join(&rel), small).ok()?;
        std::fs::write(dir.join(format!("{name}_m.jpg")), big).ok()?;
    }
    Some(format!("/{rel}"))
}

fn export_track(
    lib: &Library,
    root: &Path,
    track: &Track,
    manifest: &mut DeviceManifest,
    source_to_device: &mut HashMap<PathBuf, String>,
) -> Result<bool> {
    // The same song already on the drive from rekordbox: use that copy as it is.
    if !source_to_device.contains_key(&track.path) {
        if let Some(path) = rekordbox_copy(manifest, track) {
            source_to_device.insert(track.path.clone(), path);
            return Ok(false);
        }
    }
    let mut analysis: Analysis = match lib.load_analysis(track.id) {
        Some(mut a) => {
            // Analyses made before 3-band support: add the 3-band waveforms only.
            if a.three_band.is_empty() || a.wave < crate::analysis::WAVE {
                crate::analysis::fill_three_band(&track.path, &mut a)?;
                lib.store_analysis(track.id, &a)?;
            } else if a.phrases.is_none() && crate::analysis::ANALYZE_PHRASE.load(std::sync::atomic::Ordering::Relaxed) {
                // Analyses made before phrase analysis.
                a.phrases = crate::phrase::detect(&a);
                lib.store_analysis(track.id, &a)?;
            }
            a
        }
        None => {
            let a = analyze_file(&track.path, (track.bpm > 0.0).then_some(track.bpm))?;
            lib.store_analysis(track.id, &a)?;
            a
        }
    };
    // Phrase analysis off: the drive gets no phrases (the stored analysis keeps its own).
    if !crate::analysis::ANALYZE_PHRASE.load(std::sync::atomic::Ordering::Relaxed) {
        analysis.phrases = None;
    }

    // A track already on the drive keeps its place, unless an older export named it past
    // rekordbox's 48-character limit: then it moves to the name rekordbox would give it.
    let previous = source_to_device.get(&track.path).cloned();
    let device_path = match &previous {
        Some(p) if p.split('/').all(|c| c.chars().count() <= NAME_MAX) => p.clone(),
        _ => {
            // FAT32 and exFAT ignore case, so `Track.mp3` and `track.mp3` are one file there:
            // compare paths without case, or the second would overwrite the first.
            let taken: HashSet<String> = manifest
                .tracks
                .iter()
                .map(|t| t.device_path.as_str())
                .filter(|p| Some(*p) != previous.as_deref())
                .map(str::to_lowercase)
                .collect();
            let base = device_path_for(track);
            let mut candidate = base.clone();
            let mut n = 2;
            while taken.contains(&candidate.to_lowercase()) {
                let (stem, ext) = match base.rsplit_once('.') {
                    Some((s, e)) => (s.to_string(), format!(".{e}")),
                    None => (base.clone(), String::new()),
                };
                candidate = format!("{stem} ({n}){ext}");
                n += 1;
            }
            candidate
        }
    };

    let dest = on_device(root, &device_path);
    if let Some(old) = previous.as_deref().filter(|o| *o != device_path) {
        move_on_device(root, old, &device_path)?;
        if let Some(t) = manifest.tracks.iter().find(|t| t.device_path == old) {
            remove_analysis(root, &t.analyze_path);
        }
        for p in &mut manifest.playlists {
            for t in &mut p.tracks {
                if t == old {
                    *t = device_path.clone();
                }
            }
        }
        for b in &mut manifest.hot_cue_banks {
            for e in &mut b.entries {
                if e.track == old {
                    e.track = device_path.clone();
                }
            }
        }
        manifest.tracks.retain(|t| t.device_path != old);
    }
    let src_len = std::fs::metadata(&track.path)
        .with_context(|| format!("source file missing: {}", track.path.display()))?
        .len();
    let copied = if std::fs::metadata(&dest).map(|m| m.len()).ok() != Some(src_len) {
        std::fs::create_dir_all(dest.parent().unwrap())?;
        std::fs::copy(&track.path, &dest).context("copy audio")?;
        true
    } else {
        false
    };

    let analyze_path = free_analyze_path(manifest, &device_path);
    let dat = on_device(root, &analyze_path);
    std::fs::create_dir_all(dat.parent().unwrap())?;
    let mp3 = crate::mp3::total_samples(&track.path);
    let device_analysis = conform_to_length(&analysis, mp3.map(|m| (m.samples, m.rate)));
    let vbr_total = mp3.map_or(0, |m| m.vbr_samples.min(u64::from(u32::MAX)) as u32);
    std::fs::write(&dat, build_dat(&device_path, &device_analysis, &track.cues, vbr_total))?;
    std::fs::write(dat.with_extension("EXT"), build_ext(&device_path, &device_analysis, &track.cues))?;
    std::fs::write(dat.with_extension("2EX"), build_2ex(&device_path, &device_analysis))?;

    let mut meta = track.clone();
    meta.duration_s = analysis.duration_s as f32;
    // rekordbox measures an MP3 by its frames (see `mp3`), and stores whole seconds.
    if let Some(m) = mp3.filter(|m| m.rate > 0) {
        meta.duration_s = (m.samples as f64 / f64::from(m.rate)) as f32;
    }
    if analysis.sample_rate > 0 {
        meta.sample_rate = analysis.sample_rate;
    }
    let artwork = export_artwork(lib, root, track);
    let entry = DeviceTrack {
        artwork,
        device_path: device_path.clone(),
        source: track.path.clone(),
        meta,
        bpm: analysis.bpm,
        analyze_path,
        from_rekordbox: false,
        grid: Some(crate::device_update::grid_mark(&device_analysis.beats)),
        taken: None,
    };
    match manifest.tracks.iter_mut().find(|t| t.device_path == device_path) {
        Some(existing) => *existing = entry,
        None => manifest.tracks.push(entry),
    }
    source_to_device.insert(track.path.clone(), device_path);
    Ok(copied)
}

/// The rekordbox track on the drive with the same file as `track`: same file name (any case),
/// size and contents ([`same_contents`]). A file of the same name and size that differs (tags
/// edited in place, another master) is copied as a track of its own.
fn rekordbox_copy(manifest: &DeviceManifest, track: &Track) -> Option<String> {
    let name = track.path.file_name()?.to_string_lossy().to_lowercase();
    let len = std::fs::metadata(&track.path).ok()?.len();
    manifest
        .tracks
        .iter()
        .filter(|t| t.from_rekordbox)
        .find(|t| {
            let same_name = t.device_path.rsplit('/').next().is_some_and(|n| n.to_lowercase() == name);
            same_name && std::fs::metadata(&t.source).is_ok_and(|m| m.len() == len) && same_contents(&track.path, &t.source, len)
        })
        .map(|t| t.device_path.clone())
}

/// Whether two files of `len` bytes hold the same bytes. Files up to 2 MiB are compared
/// whole; larger ones at 16 blocks of 64 KiB spread over the file, the first and the last
/// included: tags sit at either end, and a different encode or master differs throughout.
/// That reads 1 MiB of each file however long it is, as the check runs on every export to a
/// drive rekordbox wrote and the copy is on a USB drive. Unreadable files are not the same.
pub(crate) fn same_contents(a: &Path, b: &Path, len: u64) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    const BLOCK: u64 = 64 * 1024;
    const BLOCKS: u64 = 16;
    let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else { return false };
    let ranges: Vec<(u64, u64)> = if len <= BLOCK * BLOCKS * 2 {
        vec![(0, len)]
    } else {
        (0..BLOCKS).map(|i| (i * (len - BLOCK) / (BLOCKS - 1), BLOCK)).collect()
    };
    let (mut ba, mut bb) = (Vec::new(), Vec::new());
    ranges.into_iter().all(|(at, n)| {
        let read = |f: &mut std::fs::File, buf: &mut Vec<u8>| {
            buf.clear();
            f.seek(SeekFrom::Start(at)).is_ok() && f.by_ref().take(n).read_to_end(buf).is_ok_and(|got| got as u64 == n)
        };
        read(&mut fa, &mut ba) && read(&mut fb, &mut bb) && ba == bb
    })
}

/// Where a track's analysis goes: its folder (from the path's hash, as rekordbox names it) and
/// the first `ANLZnnnn` no other track on the drive uses. Two paths can hash to one folder;
/// rekordbox then numbers the files apart, and so do we, so no other track's analysis is
/// written over.
fn free_analyze_path(manifest: &DeviceManifest, device_path: &str) -> String {
    let dir = anlz_dir(device_path);
    let taken: HashSet<&str> =
        manifest.tracks.iter().filter(|t| t.device_path != device_path).map(|t| t.analyze_path.as_str()).collect();
    (0..)
        .map(|n| format!("/{dir}/ANLZ{n:04}.DAT"))
        .find(|p| !taken.contains(p.as_str()))
        .unwrap_or_default()
}

/// Delete one track's analysis files (`.DAT`, `.EXT`, `.2EX` next to its analyze path), and
/// their folder if nothing else is left in it: rekordbox can keep another track's analysis
/// (`ANLZ0001.*`) in the same folder.
fn remove_analysis(root: &Path, analyze_path: &str) {
    if analyze_path.is_empty() {
        return;
    }
    let dat = on_device(root, analyze_path);
    for ext in ["DAT", "EXT", "2EX"] {
        let _ = std::fs::remove_file(dat.with_extension(ext));
    }
    if let Some(dir) = dat.parent() {
        let _ = std::fs::remove_dir(dir);
    }
}

/// Move a track's audio on the drive to a new device path, dropping its old analysis folder
/// and any album/artist folders left empty.
fn move_on_device(root: &Path, old: &str, new: &str) -> Result<()> {
    let from = on_device(root, old);
    let to = on_device(root, new);
    if from.exists() {
        std::fs::create_dir_all(to.parent().unwrap())?;
        std::fs::rename(&from, &to).with_context(|| format!("move {old} to {new}"))?;
    }
    let mut dir = from;
    while dir.pop() && dir.starts_with(root.join("Contents")) && dir != root.join("Contents") {
        if std::fs::remove_dir(&dir).is_err() {
            break;
        }
    }
    Ok(())
}

/// The analysis as rekordbox writes it to a device: waveforms exactly as long as the track
/// (one column per 1/150 s, rounded up, of the length rekordbox measures), and no beats whose
/// bar would run past the end.
pub fn conform_to_length(a: &Analysis, mp3: Option<(u64, u32)>) -> Analysis {
    let mut a = a.clone();
    let (samples, rate) = match mp3 {
        Some(x) => x,
        None if a.sample_rate > 0 => ((a.duration_s * f64::from(a.sample_rate)).round() as u64, a.sample_rate),
        None => return a,
    };
    let cols = (samples * 150).div_ceil(u64::from(rate)) as usize;
    if !a.detail.is_empty() {
        a.detail.resize(cols, 0);
    }
    if !a.color_detail.is_empty() {
        a.color_detail.resize(cols, 0);
    }
    if !a.three_band.is_empty() {
        a.three_band.resize(cols * 3, 0);
    }
    let end_ms = samples * 1000 / u64::from(rate);
    while a.beats.len() >= 2 {
        let n = a.beats.len();
        let interval = u64::from(a.beats[n - 1].time_ms.saturating_sub(a.beats[n - 2].time_ms));
        if u64::from(a.beats[n - 1].time_ms) + interval > end_ms {
            a.beats.pop();
        } else {
            break;
        }
    }
    a
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    crate::durable::write(path, bytes).with_context(|| format!("write {}", path.display()))
}

/// Interns names into 1-based ids.
#[derive(Default)]
struct Names {
    ids: HashMap<String, u32>,
    rows: BTreeMap<u32, String>,
}
impl Names {
    fn id(&mut self, name: &str) -> u32 {
        let name = name.trim();
        if name.is_empty() {
            return 0;
        }
        if let Some(id) = self.ids.get(name) {
            return *id;
        }
        let id = self.ids.len() as u32 + 1;
        self.ids.insert(name.to_string(), id);
        self.rows.insert(id, name.to_string());
        id
    }
}

/// The bitrate (kbps) the track row carries. For uncompressed WAV and AIFF rekordbox writes
/// rate × depth × channels / 1000 rounded down (2116 for 24-bit 44.1 kHz stereo), where the tag
/// reader rounds (2117).
fn device_bitrate(m: &Track) -> u32 {
    let (rate, depth) = (u64::from(m.sample_rate), u64::from(m.bit_depth));
    if !matches!(m.file_type_code(), 11 | 12) || rate == 0 || depth == 0 || m.bitrate == 0 {
        return m.bitrate;
    }
    let channels = ((u64::from(m.bitrate) * 1000) as f64 / (rate * depth) as f64).round().max(1.0) as u64;
    (rate * depth * channels / 1000) as u32
}

pub fn build_database(manifest: &DeviceManifest, today: &str) -> Database {
    let mut artists = Names::default();
    let mut genres = Names::default();
    let mut labels = Names::default();
    let mut keys = Names::default();
    let mut album_ids: HashMap<(String, u32), u32> = HashMap::new();
    let mut albums: BTreeMap<u32, (String, u32)> = BTreeMap::new();
    let mut by_path: HashMap<&str, u32> = HashMap::new();
    let mut artwork = Names::default();
    let mut tracks = Vec::new();

    for (i, dt) in manifest.tracks.iter().enumerate() {
        let id = i as u32 + 1;
        let m = &dt.meta;
        by_path.insert(&dt.device_path, id);
        let artist_id = artists.id(&m.artist);
        // Like rekordbox: an album's artist is the Album Artist tag, or none.
        let album_artist = artists.id(&m.album_artist);
        let album_id = if m.album.trim().is_empty() {
            0
        } else {
            let next = album_ids.len() as u32 + 1;
            let aid = *album_ids.entry((m.album.trim().to_string(), album_artist)).or_insert(next);
            albums.entry(aid).or_insert((m.album.trim().to_string(), album_artist));
            aid
        };
        let filename = dt.device_path.rsplit('/').next().unwrap_or_default().to_string();
        tracks.push(TrackRow {
            id,
            title: m.display_title(),
            artist_id,
            composer_id: artists.id(&m.composer),
            original_artist_id: artists.id(&m.original_artist),
            remixer_id: artists.id(&m.remixer),
            album_id,
            genre_id: genres.id(&m.genre),
            label_id: labels.id(&m.label),
            key_id: keys.id(&if m.key.is_empty() || dt.from_rekordbox {
                m.key.clone()
            } else if manifest.camelot_keys {
                crate::key::camelot(&m.key)
            } else {
                crate::key::classic(&m.key)
            }),
            artwork_id: dt.artwork.as_deref().map(|p| artwork.id(p)).unwrap_or(0),
            color_id: m.color,
            rating: m.rating,
            sample_rate: if m.sample_rate == 0 { 44_100 } else { m.sample_rate },
            sample_depth: if m.bit_depth == 0 { 16 } else { m.bit_depth },
            bitrate: device_bitrate(m),
            file_size: m.file_size.min(u64::from(u32::MAX)) as u32,
            duration_s: m.duration_s.floor().clamp(0.0, 65535.0) as u16,
            tempo: (dt.bpm * 100.0).round() as u32,
            track_number: m.track_number,
            disc_number: m.disc_number,
            year: m.year,
            play_count: 0,
            file_type: m.file_type_code(),
            isrc: m.isrc.clone(),
            comment: m.comment.clone(),
            mix_name: String::new(),
            date_added: m.date_added.clone(),
            release_date: String::new(),
            analyze_path: dt.analyze_path.clone(),
            // rekordcraft does not keep the file's creation date; rekordbox's is the date added
            // on most tracks.
            date_created: m.date_added.clone(),
            filename,
            file_path: dt.device_path.clone(),
        });
    }

    // Folders first (one node per distinct folder path), then playlists inside them.
    let mut playlists: Vec<PlaylistNode> = Vec::new();
    let mut folder_ids: HashMap<Vec<String>, u32> = HashMap::new();
    let mut sort: HashMap<u32, u32> = HashMap::new();
    let mut next_id = 1u32;
    let mut node = |playlists: &mut Vec<PlaylistNode>, parent: u32, name: &str, is_folder: bool, track_ids: Vec<u32>, artwork_id: u32| {
        let order = sort.entry(parent).or_insert(0);
        let id = next_id;
        next_id += 1;
        playlists.push(PlaylistNode { id, parent_id: parent, sort_order: *order, is_folder, name: name.to_string(), track_ids, artwork_id });
        *order += 1;
        id
    };
    for p in &manifest.playlists {
        let mut parent = 0;
        for depth in 1..=p.folder.len() {
            let path = p.folder[..depth].to_vec();
            parent = match folder_ids.get(&path) {
                Some(id) => *id,
                None => {
                    let id = node(&mut playlists, parent, &path[depth - 1], true, Vec::new(), 0);
                    folder_ids.insert(path, id);
                    id
                }
            };
        }
        let ids = p.tracks.iter().filter_map(|d| by_path.get(d.as_str()).copied()).collect();
        let picture = p.artwork.as_deref().map_or(0, |a| artwork.id(a));
        node(&mut playlists, parent, &p.name, false, ids, picture);
    }

    // Hot Cue Bank Lists: one point per slot; slots whose track is gone are dropped.
    let mut bank_points = Vec::new();
    let mut hot_cue_banks: Vec<BankNode> = Vec::new();
    let mut bank_folders: HashMap<&[String], u32> = HashMap::new();
    for b in &manifest.hot_cue_banks {
        let mut add = |parent_id: u32, node: BankNode| {
            let id = hot_cue_banks.len() as u32 + 1;
            let sort_order = hot_cue_banks.iter().filter(|x| x.parent_id == parent_id).count() as u32;
            hot_cue_banks.push(BankNode { id, parent_id, sort_order, ..node });
            id
        };
        let mut parent = 0;
        for depth in 1..=b.folder.len() {
            let name = b.folder[depth - 1].clone();
            parent = *bank_folders.entry(&b.folder[..depth]).or_insert_with(|| add(parent, BankNode { is_folder: true, name, ..Default::default() }));
        }
        let mut entries = Vec::new();
        for (i, e) in b.entries.iter().enumerate() {
            let Some(track_id) = by_path.get(e.track.as_str()).copied() else { continue };
            let id = bank_points.len() as u32 + 1;
            bank_points.push(BankPoint { id, track_id, in_ms: e.time_ms, out_ms: e.loop_end_ms });
            entries.push((e.pad(i), track_id, id));
        }
        let artwork_id = b.artwork.as_deref().map_or(0, |a| artwork.id(a));
        add(parent, BankNode { name: b.name.clone(), entries, artwork_id, ..Default::default() });
    }

    let history = manifest
        .history
        .iter()
        .enumerate()
        .map(|(i, h)| (i as u32 + 1, h.name.clone(), h.tracks.iter().filter_map(|d| by_path.get(d.as_str()).copied()).collect()))
        .collect();

    Database {
        history,
        tracks,
        artists: artists.rows,
        albums,
        genres: genres.rows,
        labels: labels.rows,
        keys: keys.rows,
        artwork: artwork.rows,
        playlists,
        today: today.to_string(),
        hot_cue_banks,
        bank_points,
    }
}

/// Read a drive's `export.pdb` back and compare it with its manifest: every track listed with
/// its audio and analysis files present, every playlist and bank list with the same tracks in
/// the same order.
pub fn check_device(device_root: &Path, manifest: &DeviceManifest) -> DeviceCheck {
    let mut c = DeviceCheck::default();
    let pdb_dir = device_root.join("PIONEER/rekordbox");
    let bytes = match std::fs::read(pdb_dir.join("export.pdb")) {
        Ok(b) => b,
        Err(e) => {
            c.problems.push(format!("export.pdb cannot be read: {e}"));
            return c;
        }
    };
    if !pdb_dir.join("exportExt.pdb").exists() {
        c.problems.push("exportExt.pdb is missing".into());
    }
    let dev = crate::pdb::read_contents(&bytes);
    c.tracks = dev.tracks.len();
    c.playlists = dev.playlists.iter().filter(|p| !p.2).count();
    c.banks = dev.banks.len();
    let mut more = 0;
    let mut problem = |c: &mut DeviceCheck, s: String| {
        if c.problems.len() < 20 {
            c.problems.push(s);
        } else {
            more += 1;
        }
    };

    if dev.tracks.len() != manifest.tracks.len() {
        problem(&mut c, format!("{} tracks in export.pdb, {} expected", dev.tracks.len(), manifest.tracks.len()));
    }
    let on_db: std::collections::HashSet<&str> = dev.tracks.values().map(|s| s.as_str()).collect();
    for t in &manifest.tracks {
        let name = t.meta.display_title();
        if !on_db.contains(t.device_path.as_str()) {
            problem(&mut c, format!("{name}: not in export.pdb"));
            continue;
        }
        match std::fs::metadata(on_device(device_root, &t.device_path)) {
            Err(_) => problem(&mut c, format!("{name}: audio file missing on the drive")),
            Ok(m) => {
                if let Ok(src) = std::fs::metadata(&t.source) {
                    if src.len() != m.len() {
                        problem(&mut c, format!("{name}: audio file on the drive is {} bytes, the source is {}", m.len(), src.len()));
                    }
                }
            }
        }
        // The analysis is where the track's row says (rekordbox may name it ANLZ0001.*); a
        // rekordbox track it never analysed has none.
        if t.analyze_path.is_empty() {
            continue;
        }
        let dat = on_device(device_root, &t.analyze_path);
        let ext = dat.with_extension("EXT");
        for f in [dat, ext] {
            if !f.exists() {
                let file = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
                problem(&mut c, format!("{name}: {file} missing"));
            }
        }
    }

    let path_of = |id: &u32| dev.tracks.get(id).cloned().unwrap_or_default();
    for p in &manifest.playlists {
        let found = dev.playlists.iter().find(|d| !d.2 && d.3 == p.name && dev.folder_path(d.1) == p.folder);
        match found {
            None => problem(&mut c, format!("Playlist {}: not in export.pdb", p.name)),
            Some(d) => {
                let paths: Vec<String> = d.4.iter().map(path_of).collect();
                if paths != p.tracks {
                    problem(&mut c, format!("Playlist {}: {} tracks on the drive, {} expected", p.name, paths.len(), p.tracks.len()));
                }
            }
        }
    }
    for b in &manifest.hot_cue_banks {
        match dev.banks.iter().find(|d| d.name == b.name && d.folder == b.folder) {
            None => problem(&mut c, format!("Hot Cue Bank List {}: not in export.pdb", b.name)),
            Some(d) => {
                let want: Vec<(u32, String, u32, Option<u32>)> = b
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| on_db.contains(e.track.as_str()))
                    .map(|(i, e)| (e.pad(i), e.track.clone(), e.time_ms, e.loop_end_ms))
                    .collect();
                let got: Vec<(u32, String, u32, Option<u32>)> = d.slots.iter().map(|(n, t, i, o)| (*n, path_of(t), *i, *o)).collect();
                if want != got {
                    problem(&mut c, format!("Hot Cue Bank List {}: slots differ from what was exported", b.name));
                }
            }
        }
    }
    if more > 0 {
        c.problems.push(format!("… and {more} more"));
    }
    c
}

/// Offset added to library tag ids on export so they never collide with category ids.
const TAG_ID_BASE: u32 = 0x100;

/// `exportExt.pdb`: My Tag categories, tags and which tracks carry them. Track ids follow the
/// same numbering as [`build_database`].
pub fn build_ext_database(manifest: &DeviceManifest) -> ExtDatabase {
    let categories = manifest
        .my_tags
        .iter()
        .map(|c| TagCategoryRow {
            id: c.id,
            name: c.name.clone(),
            tags: c.tags.iter().map(|t| (t.id + TAG_ID_BASE, t.name.clone())).collect(),
        })
        .collect();
    let known: std::collections::HashSet<u32> = manifest.my_tags.iter().flat_map(|c| &c.tags).map(|t| t.id).collect();
    let track_tags = manifest
        .tracks
        .iter()
        .enumerate()
        .flat_map(|(i, t)| {
            let known = &known;
            t.meta.tags.iter().filter(move |g| known.contains(g)).map(move |g| (i as u32 + 1, g + TAG_ID_BASE))
        })
        .collect();
    ExtDatabase { categories, track_tags }
}

/// True for a drive mounted right at `path` that Finder shows: not a plain folder (such as
/// `.timemachine`) and not a hidden system volume (`Recovery`, mounted `nobrowse`).
#[cfg(target_os = "macos")]
fn is_user_volume(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c_path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c_path.as_ptr(), &mut st) } != 0 {
        return false;
    }
    let mounted_on = unsafe { std::ffi::CStr::from_ptr(st.f_mntonname.as_ptr()) };
    mounted_on.to_bytes() == path.as_os_str().as_bytes() && st.f_flags & libc::MNT_DONTBROWSE as u32 == 0
}

/// A drive's file system, as far as players and rekordbox tell them apart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FileSystem {
    /// FAT, HFS+, or one that is not known: nothing speaks against it.
    #[default]
    Other,
    /// Only newer players read it.
    ExFat,
    Ntfs,
    Apfs,
}

impl FileSystem {
    /// By the system's name for it, which drivers from others vary (`ufsd_NTFS`).
    fn named(name: &str) -> Self {
        let name = name.to_ascii_lowercase();
        let is = |s: &str| name.contains(s);
        if is("ntfs") {
            Self::Ntfs
        } else if is("apfs") {
            Self::Apfs
        } else if is("exfat") {
            Self::ExFat
        } else {
            Self::Other
        }
    }

    /// rekordbox refuses drives with NTFS and APFS, which no player reads.
    pub fn supported(self) -> bool {
        !matches!(self, Self::Ntfs | Self::Apfs)
    }
}

/// The file system of the drive mounted at `root`.
pub fn file_system(root: &Path) -> FileSystem {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(c_path) = std::ffi::CString::new(root.as_os_str().as_bytes()) else { return FileSystem::Other };
        let mut st: libc::statfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statfs(c_path.as_ptr(), &mut st) } != 0 {
            return FileSystem::Other;
        }
        FileSystem::named(&unsafe { std::ffi::CStr::from_ptr(st.f_fstypename.as_ptr()) }.to_string_lossy())
    }
    #[cfg(windows)]
    {
        FileSystem::named(&crate::windrive::file_system(root))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = root;
        FileSystem::Other
    }
}

/// Mounted removable volumes. macOS: the drives under `/Volumes` Finder shows, except the
/// system disk.
/// Windows: the external drives ([`crate::windrive::is_external`]), never the system drive.
pub fn list_devices() -> Vec<PathBuf> {
    let mut out = Vec::new();
    // Diagnostic branch: a virtual disk is on no external bus.
    out.extend(std::env::var("RC_DRIVE").map(PathBuf::from));
    #[cfg(windows)]
    {
        // The kind of drive first: a disconnected network drive answers `is_dir` after half a
        // minute.
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_ascii_uppercase();
        for letter in b'A'..=b'Z' {
            let drive = format!("{}:", letter as char);
            let root = PathBuf::from(format!("{drive}\\"));
            if drive != system && crate::windrive::is_external(&root) && root.is_dir() {
                out.push(root);
            }
        }
    }
    if let Ok(rd) = std::fs::read_dir("/Volumes") {
        for e in rd.flatten() {
            let p = e.path();
            let is_root_link = std::fs::canonicalize(&p).map(|c| c == Path::new("/")).unwrap_or(false);
            #[cfg(target_os = "macos")]
            let shown = is_user_volume(&p);
            #[cfg(not(target_os = "macos"))]
            let shown = true;
            if p.is_dir() && !is_root_link && shown {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod setting_tests {
    use super::*;

    #[test]
    fn file_systems_players_cannot_read_are_told_apart() {
        for (name, fs, ok) in [
            ("NTFS", FileSystem::Ntfs, false),
            ("ufsd_NTFS", FileSystem::Ntfs, false),
            ("apfs", FileSystem::Apfs, false),
            ("exfat", FileSystem::ExFat, true),
            ("exFAT", FileSystem::ExFat, true),
            ("msdos", FileSystem::Other, true),
            ("FAT32", FileSystem::Other, true),
            ("hfs", FileSystem::Other, true),
            ("", FileSystem::Other, true),
        ] {
            assert_eq!((FileSystem::named(name), fs.supported()), (fs, ok), "{name}");
        }
        assert_eq!(file_system(Path::new("/no such drive")), FileSystem::Other);
        #[cfg(target_os = "macos")]
        assert_eq!(file_system(Path::new("/")), FileSystem::Apfs);
    }

    #[test]
    fn wav_bitrate_is_rounded_down_like_rekordbox() {
        let t = |path: &str, bitrate, bit_depth| Track { path: path.into(), bitrate, bit_depth, sample_rate: 44_100, ..Default::default() };
        // 44100 × 24 × 2 = 2116.8 kbps: rekordbox writes 2116, the tag reader says 2117.
        assert_eq!(device_bitrate(&t("/m/a.wav", 2117, 24)), 2116);
        assert_eq!(device_bitrate(&t("/m/a.aiff", 1411, 16)), 1411);
        assert_eq!(device_bitrate(&t("/m/mono.wav", 1058, 24)), 1058);
        assert_eq!(device_bitrate(&t("/m/a.mp3", 320, 16)), 320);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn plain_folder_is_not_a_drive() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_user_volume(dir.path()));
    }

    #[test]
    fn bundled_setting_files_have_valid_checksums() {
        for (name, b) in SETTINGS_FILES {
            let len = u32::from_le_bytes([b[100], b[101], b[102], b[103]]) as usize;
            if name == "DJMMYSETTING.DAT" {
                continue; // its checksum covers the whole file
            }
            let stored = u16::from_le_bytes([b[104 + len], b[105 + len]]);
            assert_eq!(crc16_xmodem(&b[104..104 + len]), stored, "{name}");
        }
    }

    #[test]
    fn writes_player_settings() {
        let dir = tempfile::tempdir().unwrap();
        let ps = PlayerSettings { waveform_color: 2, waveform_left: true, key_alphanumeric: true, divisions_phrase: false };
        write_player_settings(dir.path(), &ps).unwrap();
        let dev = std::fs::read(dir.path().join("PIONEER/DEVSETTING.DAT")).unwrap();
        assert_eq!((dev[114], dev[116], dev[117]), (0x04, 2, 2));
        assert_eq!(u16::from_le_bytes([dev[136], dev[137]]), crc16_xmodem(&dev[104..136]));
        let my2 = std::fs::read(dir.path().join("PIONEER/MYSETTING2.DAT")).unwrap();
        assert_eq!(my2[108], 0x80);
        assert_eq!(u16::from_le_bytes([my2[144], my2[145]]), crc16_xmodem(&my2[104..144]));
        // The rest of the files is untouched.
        let orig = SETTINGS_FILES[0].1;
        assert_eq!(&dev[..114], &orig[..114]);
    }

    /// Large files are compared at their ends and between: a tag edited at either end, or
    /// other audio throughout, makes them differ; unreadable files never match.
    #[test]
    fn same_contents_sees_ends_and_body() {
        let dir = tempfile::tempdir().unwrap();
        let len = 5 * 1024 * 1024 + 123;
        let bytes: Vec<u8> = (0..len).map(|i| (i * 7 % 251) as u8).collect();
        let (a, b) = (dir.path().join("a.mp3"), dir.path().join("b.mp3"));
        std::fs::write(&a, &bytes).unwrap();
        std::fs::write(&b, &bytes).unwrap();
        assert!(same_contents(&a, &b, len as u64));
        for at in [10, len - 1, 7 * (len - 64 * 1024) / 15 + 100] {
            let mut other = bytes.clone();
            other[at] ^= 1;
            std::fs::write(&b, &other).unwrap();
            assert!(!same_contents(&a, &b, len as u64), "a change at {at}");
        }
        assert!(!same_contents(&a, &dir.path().join("gone.mp3"), len as u64));
        // Small files are compared whole.
        std::fs::write(&a, b"abcdef").unwrap();
        std::fs::write(&b, b"abcdeg").unwrap();
        assert!(!same_contents(&a, &b, 6));
    }
}
