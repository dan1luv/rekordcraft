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
//! place among its siblings; a playlist's tracks and their order. Other track data (tags) is
//! still only read from rekordbox.
//!
//! **Cues** live in `djmdCue` only (rbxport writes no analysis file for them). A cue whose slot,
//! start and end are unchanged keeps its row (and its colour); others are added or deleted.
//! New rows are shaped like rekordbox's own: a decimal id below 2³², `InFrame` = ms × 0.15
//! (150 frames a second), `OutMsec` −1 and `OutFrame` 0 without a loop, the MPEG fields,
//! `CueMicrosec` and `BeatLoopSize` 0, `Color` 255 on a memory cue and −1 on a hot one,
//! `ColorTableIndex` 0 (the slot's default colour), the track's `UUID` as `ContentUUID`.
//!
//! **Beat grids** live in the track's analysis files under rekordbox's `share` folder: the
//! `.DAT`'s `PQTZ` is replaced, the `.EXT`'s extended grid `PQT2` is emptied as rekordbox
//! empties it on an edit, both files are copied aside first, and the row's `BPM` and
//! `AnalysisUpdated` (its first character moved on by one, as rekordbox's own
//! `modifyAnalysisUpdated` does) are set in the same transaction as the rest; if that fails,
//! the files are put back.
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
use std::collections::{BTreeMap, HashMap, HashSet};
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
    pub tracks: BTreeMap<String, TrackFields>,
    pub playlists: BTreeMap<String, Node>,
    /// Each track's cues, in a fixed order.
    #[serde(default)]
    pub cues: BTreeMap<String, Vec<CueKey>>,
    /// Each track's beat grid, as tempo sections.
    #[serde(default)]
    pub grids: BTreeMap<String, Vec<crate::analysis::GridSection>>,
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
}

/// A track's cues in a fixed order.
pub fn cue_keys(cues: &[crate::anlz::Cue]) -> Vec<CueKey> {
    let mut k: Vec<CueKey> = cues
        .iter()
        .map(|c| CueKey { hot: c.hot_cue, start_ms: c.time_ms, end_ms: c.loop_end_ms, comment: c.comment.clone(), active: c.active_loop && c.hot_cue == 0 })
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
            tracks: rb.tracks.iter().map(|t| (t.id.clone(), TrackFields::of_rb(t))).collect(),
            cues: rb.tracks.iter().map(|t| (t.id.clone(), cue_keys(&t.cues))).collect(),
            grids: rb.tracks.iter().filter(|t| !t.grid.is_empty()).map(|t| (t.id.clone(), t.grid.clone())).collect(),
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
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wanted {
    /// Linked tracks and playlists, as [`Base`] would hold them.
    pub state: Base,
    /// Playlists and folders made here, parents before children.
    pub new: Vec<NewNode>,
    /// Beat grids edited here: (rekordbox id, the beats).
    pub grids: Vec<(String, Vec<crate::analysis::Beat>)>,
}

impl Wanted {
    /// Whether anything differs from `base`: there is something to write.
    pub fn differs(&self, base: &Base) -> bool {
        !self.new.is_empty()
            || !self.grids.is_empty()
            || self.state.tracks.iter().any(|(k, v)| base.tracks.get(k) != Some(v))
            || self.state.cues.iter().any(|(k, v)| base.cues.get(k).is_some_and(|b| b != v))
            || self.state.playlists != base.playlists
    }
}

/// What rekordbox should hold according to this library: linked tracks' fields, and the
/// playlist tree (intelligent playlists, which are rules here, stay out of it).
pub fn wanted(lib: &Library) -> Wanted {
    let mut w = Wanted::default();
    let mut content: HashMap<u32, String> = HashMap::new();
    for t in &lib.tracks {
        if let Some(rb) = &t.rekordbox_id {
            content.insert(t.id, rb.clone());
            w.state.tracks.insert(rb.clone(), TrackFields { rating: t.rating, color: t.color, comment: t.comment.clone() });
            w.state.cues.insert(rb.clone(), cue_keys(&t.cues));
        }
    }
    let pushable = |p: &&crate::library::Playlist| p.smart.is_none();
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
    w
}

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
    for table in ["djmdMixerParam", "djmdContent", "djmdPlaylist", "djmdSongPlaylist", "djmdSongHotCueBanklist"] {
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

/// Write `bytes` to `path` through a temporary file beside it, so a crash leaves the old file
/// or the new one.
fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("rekordcraft-tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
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
        let mut free: Vec<Option<&Member>> = live.iter().map(Some).collect();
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
        let mut st = tx.prepare("SELECT ID, Kind, InMsec, OutMsec, COALESCE(Comment, '') FROM djmdCue WHERE ContentID = ?1 AND rb_local_deleted = 0")?;
        let live: Vec<(String, i64, i64, Option<i64>, String)> = st.query_map([content], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<_>>()?;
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
                 VALUES (?1, ?2, ?3, ?4, 0, 0, ?5, ?6, 0, 0, ?7, ?8, 0, 0, ?9, 0, 0, NULL, NULL, ?10, ?11, 0, 0, 0, 0, NULL, ?12, ?13, ?13)",
                params![id, content, start, start * 150 / 1000, out_ms, out_frame, cue_kind(k), if k.hot == 0 { 255 } else { -1 }, k.comment, content_uuid, rng.uuid4(), bump(&mut usn), now],
            )?;
        }
    }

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
        Ok(())
    })();
    let restore = |rewritten: &[(PathBuf, PathBuf)]| {
        for (path, copy) in rewritten {
            let _ = std::fs::copy(copy, path);
        }
    };
    if let Err(e) = result {
        restore(&rewritten);
        return Err(e);
    }

    if usn > first {
        let set = tx.execute("UPDATE agentRegistry SET int_1 = ?1, updated_at = ?2 WHERE registry_id = 'localUpdateCount'", params![usn - 1, now])?;
        if set != 1 {
            bail!("rekordbox's change counter is missing or doubled");
        }
    }
    if let Err(e) = tx.commit() {
        restore(&rewritten);
        return Err(e.into());
    }
    Ok(Written { created: made.into_iter().collect(), base: state, rows, backup: None, grids })
}

impl Library {
    /// After a [`write`]: the playlists made in rekordbox are linked to theirs, and what both
    /// now agree on is kept, grids written included.
    pub fn rekordbox_written(&mut self, w: &Written) {
        for (id, rb) in &w.created {
            if let Some(p) = self.playlist_mut(*id) {
                p.rekordbox_id = Some(rb.clone());
            }
        }
        for (content, secs) in &w.grids {
            if let Some(id) = self.tracks.iter().find(|t| t.rekordbox_id.as_deref() == Some(content)).map(|t| t.id) {
                self.rekordbox_grids.insert(id, crate::rbxml::grid_hash(secs));
            }
        }
        self.rekordbox_base = Some(w.base.clone());
    }

    /// Whether what the two last agreed on predates cue and grid syncing: rekordbox's
    /// library should be read again before anything is written.
    pub fn rekordbox_base_stale(&self) -> bool {
        self.rekordbox_base.as_ref().is_some_and(|b| !b.tracks.is_empty() && b.cues.is_empty() && b.grids.is_empty())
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
            let Ok(m) = std::fs::metadata(self.analysis_path(id)) else { continue };
            let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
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
                 ReleaseYear, TrackNo, DiscNo, BPM, Length, Rating, ColorID, StockDate, AnalysisDataPath, AnalysisUpdated, {sync});
             create table djmdArtist (ID, Name); create table djmdAlbum (ID, Name); create table djmdGenre (ID, Name);
             create table djmdLabel (ID, Name); create table djmdKey (ID, ScaleName); create table djmdColor (ID, SortKey);
             insert into djmdColor values ('1', 1), ('2', 2), ('3', 3);
             create table djmdCue (ID, ContentID, InMsec, InFrame, InMpegFrame, InMpegAbs, OutMsec, OutFrame, OutMpegFrame, OutMpegAbs,
                 Kind, Color, ColorTableIndex, ActiveLoop, Comment, BeatLoopSize, CueMicrosec, InPointSeekInfo, OutPointSeekInfo, ContentUUID, {sync});
             create table djmdPlaylist (ID, Seq, Name, ImagePath, Attribute, ParentID, SmartList, {sync});
             create table djmdSongPlaylist (ID, PlaylistID, ContentID, TrackNo, {sync});"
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
        let new = lib.create_node("Made here", 0, false);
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
        assert_eq!(pl, [("First renamed", vec!["2".to_string(), "1".to_string()]), ("Made here", vec!["2".to_string()])], "the Smart list keeps its place, unread");
        let seqs: Vec<(String, i64)> = {
            let mut st = c.prepare("select Name, Seq from djmdPlaylist where ParentID = 'root' and rb_local_deleted = 0 order by Seq").unwrap();
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
        };
        assert_eq!(seqs.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["First renamed", "Smart", "Made here"], "rekordbox's own list keeps its place; the new one is appended");

        // Reading back changes nothing here.
        lib.sync_rekordbox(&rb);
        assert_eq!(names(&lib, 0), ["First renamed", "Made here"]);
        assert!(lib.rekordbox_changes().is_none());

        // Both sides change: rekordbox renames, this library rates. Each keeps the other's.
        c.execute("update djmdPlaylist set Name = 'Renamed in rekordbox' where ID = 'p1'", []).unwrap();
        lib.track_mut(b).unwrap().rating = 2;
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert_eq!(names(&lib, 0)[0], "Renamed in rekordbox");
        assert_eq!(lib.track(b).unwrap().rating, 2, "the rating made here stays");
        let w = lib.rekordbox_changes().unwrap();
        assert_eq!(w.state.tracks["2"].rating, 2);
        // And when both change the same thing, rekordbox's wins.
        lib.track_mut(a).unwrap().comment = "here".into();
        c.execute("update djmdContent set Commnt = 'there' where ID = '1'", []).unwrap();
        lib.sync_rekordbox(&read(&c, dir.path()));
        assert_eq!(lib.track(a).unwrap().comment, "there");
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
        t.cues.push(Cue::point(2, 3000));
        t.cues.push(Cue { hot_cue: 0, time_ms: 5000, loop_end_ms: Some(6000), comment: String::new(), active_loop: true });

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
        assert_eq!((b.1, b.2, b.3, b.4, b.5, b.6, b.8.as_str()), (2, 3000, 450, -1, 0, -1000, "uuid-1"), "hot cue B as rekordbox writes one");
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
    }
}
