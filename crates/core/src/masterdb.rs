//! Reading rekordbox 6/7's own library, `master.db`, without an XML export.
//!
//! `master.db` is SQLite encrypted with SQLCipher 4 (default settings). rekordbox's agent keeps
//! the passphrase in its `options.json` under `dp`: base64 of the passphrase encrypted with
//! Blowfish (ECB, big-endian) under a fixed key, with no padding scheme (the plaintext is padded
//! with zeros and trimmed). The same `dp` has been seen on every install, so a library without
//! an `options.json` (another computer's, a backup) is opened with it.
//!
//! The way to the key and the database follows rbxport (`crates/rbl-db/src/key.rs` and
//! `locate.rs`), Copyright (C) the rbxport authors, GPL-2.0-or-later.
//!
//! [`crate::library::Library::sync_rekordbox`] mirrors what is read here; the app does that at
//! start and whenever [`signature`] changes, so rekordbox's playlists simply show up.
//!
//! Reading never touches rekordbox's files (writing back is [`crate::rbsync`]): `master.db` and its `-wal`/`-shm` files are copied to a temporary
//! folder and the copy is opened read-only, so rekordbox may stay open and nothing of its
//! library can change.

use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::anlz::Cue;
use crate::rbxml::{RbCollection, RbNode, RbTagCategory, RbTrack};

/// The Blowfish key rekordbox's agent wraps the passphrase with.
const MAGIC: &[u8] = b"ZOwUlUZYqe9Rdm6j";

/// The wrapped passphrase found in every `options.json` seen so far (rekordbox 6 and 7, macOS
/// and Windows).
pub const REKORDBOX_DP: &str = "FJ9s0iA+hiPZgURNVQNg+Aj/UQ41IlitwloFsPnU3sISVHn5EVNQwthYGuUdAryEcCzJZHnZ5Q7JoupTY9FDRw==";

/// Where rekordbox keeps its library and the passphrase that opens it.
#[derive(Debug, Clone)]
pub struct Location {
    pub db: PathBuf,
    pub passphrase: String,
    /// rekordbox's share folder (analysis files are under `share/PIONEER/USBANLZ`).
    pub share: PathBuf,
}

/// The agent's `options.json`.
fn options_json() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("Pioneer/rekordboxAgent/storage/options.json"))
}

/// rekordbox's data folder: `~/Library/Pioneer/rekordbox` on macOS, `%APPDATA%\Pioneer\rekordbox`
/// on Windows.
fn default_root() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(dirs::home_dir()?.join("Library/Pioneer/rekordbox"))
    } else {
        Some(dirs::config_dir()?.join("Pioneer/rekordbox"))
    }
}

/// rekordbox's library on this computer, if it has one.
pub fn locate() -> Option<Location> {
    let (mut db, mut dp) = (None, None);
    if let Some(text) = options_json().and_then(|p| std::fs::read_to_string(p).ok()) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            for o in v.get("options").and_then(|o| o.as_array()).into_iter().flatten() {
                match (o.get(0).and_then(|k| k.as_str()), o.get(1).and_then(|v| v.as_str())) {
                    (Some("db-path"), Some(p)) => db = Some(PathBuf::from(p)),
                    (Some("dp"), Some(d)) => dp = Some(d.to_owned()),
                    _ => {}
                }
            }
        }
    }
    let db = db.filter(|p| p.is_file()).or_else(|| default_root().map(|r| r.join("master.db")).filter(|p| p.is_file()))?;
    let passphrase = dp.and_then(|d| passphrase(&d).ok()).or_else(|| passphrase(REKORDBOX_DP).ok())?;
    let share = db.parent()?.join("share");
    Some(Location { db, passphrase, share })
}

/// The SQLCipher passphrase from the agent's `dp`.
pub fn passphrase(dp: &str) -> Result<String> {
    use blowfish::cipher::{BlockDecrypt, KeyInit};
    let mut data = base64(dp.trim()).context("dp is not base64")?;
    if data.is_empty() || data.len() % 8 != 0 {
        bail!("dp is {} bytes, not whole Blowfish blocks", data.len());
    }
    let bf: blowfish::Blowfish = blowfish::Blowfish::new_from_slice(MAGIC).map_err(|e| anyhow::anyhow!("{e}"))?;
    for block in data.as_chunks_mut::<8>().0 {
        bf.decrypt_block(block.into());
    }
    let end = data.iter().rposition(|b| *b != 0 && !b.is_ascii_whitespace()).map_or(0, |i| i + 1);
    data.truncate(end);
    String::from_utf8(data).context("passphrase is not UTF-8")
}

/// Standard base64 (with padding).
fn base64(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let s = s.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    for chunk in s.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * i);
        }
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..chunk.len().saturating_sub(1)]);
    }
    Some(out)
}

/// A read-only connection to a copy of the library (the copy lives as long as the value).
pub struct Snapshot {
    pub conn: rusqlite::Connection,
    _dir: tempfile::TempDir,
}

/// Copy `db` (with its write-ahead log) and open the copy with `passphrase`.
pub fn open(db: &Path, passphrase: &str) -> Result<Snapshot> {
    let dir = tempfile::tempdir()?;
    let copy = dir.path().join("master.db");
    std::fs::copy(db, &copy).with_context(|| format!("copy {}", db.display()))?;
    for ext in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{ext}", db.display()));
        if side.is_file() {
            std::fs::copy(&side, dir.path().join(format!("master.db{ext}")))?;
        }
    }
    // Read-write on the copy, so SQLite can apply the write-ahead log; the original is untouched.
    let conn = rusqlite::Connection::open(&copy)?;
    conn.pragma_update(None, "key", passphrase)?;
    conn.query_row("select count(*) from sqlite_master", [], |r| r.get::<_, i64>(0)).context("rekordbox library: wrong key or not a rekordbox database")?;
    Ok(Snapshot { conn, _dir: dir })
}

/// What a read found besides the collection.
#[derive(Debug, Default)]
pub struct ReadNotes {
    /// Intelligent playlists, which are rules rather than lists: not brought in.
    pub smart_playlists: usize,
}

/// The library as an [`RbCollection`], the same shape an XML export gives, so it goes in
/// through [`crate::library::Library::import_rekordbox`]. Tracks carry rekordbox's tags,
/// rating, colour, key, hot and memory cues (from `djmdCue`) and beat grid (from the track's
/// analysis file under `share`). Rows rekordbox has deleted but not yet synced are left out.
pub fn read(loc: &Location) -> Result<(RbCollection, ReadNotes)> {
    let snap = open(&loc.db, &loc.passphrase)?;
    read_conn(&snap.conn, &loc.share)
}

pub(crate) fn read_conn(c: &rusqlite::Connection, share: &Path) -> Result<(RbCollection, ReadNotes)> {
    let mut notes = ReadNotes::default();
    let mut cues: HashMap<String, Vec<Cue>> = HashMap::new();
    {
        let mut st = c.prepare("select ContentID, InMsec, OutMsec, Kind, ActiveLoop, Comment, Color, ColorTableIndex from djmdCue where coalesce(rb_local_deleted, 0) = 0 order by ContentID, Kind, InMsec")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let kind: i64 = r.get(3)?;
            // Kind: 0 memory cue, 4 the memory loop that is the track's Active Loop (rekordbox
            // marks it by the kind, per rbxport's notes), 1–3 hot cues A–C, 5–9 hot cues D–H.
            let hot_cue = match kind {
                0 | 4 => 0,
                1..=3 => kind as u32,
                5..=9 => kind as u32 - 1,
                _ => continue,
            };
            let time: i64 = r.get(1)?;
            let out: Option<i64> = r.get(2)?;
            cues.entry(r.get(0)?).or_default().push(Cue {
                hot_cue,
                time_ms: time.max(0) as u32,
                loop_end_ms: out.filter(|o| *o > time).map(|o| o as u32),
                comment: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                active_loop: kind == 4 || r.get::<_, Option<i64>>(4)?.unwrap_or(0) != 0,
                color: crate::rbsync::cue_color(kind, r.get(6)?, r.get(7)?),
            });
        }
    }
    // My Tags: categories (Attribute 1 under root) and their tags (Attribute 0), by Seq.
    let mut my_tags: Vec<RbTagCategory> = Vec::new();
    let mut track_tags: HashMap<String, Vec<String>> = HashMap::new();
    let has = |t: &str| c.query_row("select count(*) from sqlite_master where type = 'table' and name = ?1", [t], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0;
    if has("djmdMyTag") {
        let mut st = c.prepare("select ID, coalesce(Name, ''), coalesce(Attribute, 0), coalesce(ParentID, ''), coalesce(Seq, 0) from djmdMyTag where coalesce(rb_local_deleted, 0) = 0 order by Seq, ID")?;
        let rows: Vec<(String, String, i64, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
        for (id, name, attr, parent) in &rows {
            if *attr == 1 && parent == "root" {
                my_tags.push(RbTagCategory { id: id.clone(), name: name.clone(), tags: Vec::new() });
            }
        }
        for (id, name, attr, parent) in &rows {
            if *attr == 0 {
                if let Some(cat) = my_tags.iter_mut().find(|c| &c.id == parent) {
                    cat.tags.push((id.clone(), name.clone()));
                }
            }
        }
        if has("djmdSongMyTag") {
            let mut st = c.prepare("select ContentID, MyTagID from djmdSongMyTag where coalesce(rb_local_deleted, 0) = 0")?;
            let mut rows = st.query([])?;
            while let Some(r) = rows.next()? {
                track_tags.entry(r.get(0)?).or_default().push(r.get(1)?);
            }
        }
    }
    // Auto Gain: a 32-bit float (a factor) in two halves.
    let mut gains: HashMap<String, f32> = HashMap::new();
    if has("djmdMixerParam") {
        let mut st = c.prepare("select ContentID, GainHigh, GainLow from djmdMixerParam where coalesce(rb_local_deleted, 0) = 0 and ContentID is not null and GainHigh is not null and GainLow is not null")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let (high, low): (i64, i64) = (r.get(1)?, r.get(2)?);
            let gain = f32::from_bits((high as u32 & 0xffff) << 16 | (low as u32 & 0xffff));
            if gain.is_normal() && gain > 0.0 {
                gains.insert(r.get(0)?, 20.0 * gain.log10());
            }
        }
    }
    let mut tracks = Vec::new();
    {
        let mut st = c.prepare(
            "select c.ID, c.FolderPath, c.Title, ar.Name, al.Name, g.Name, l.Name, rm.Name, cp.Name, c.Commnt, k.ScaleName,
                    c.ReleaseYear, c.TrackNo, c.DiscNo, c.BPM, c.Length, c.Rating, co.SortKey, c.StockDate, c.AnalysisDataPath,
                    aa.Name, orig.Name, c.Lyricist, c.ReleaseDate, c.DJPlayCount, c.HotCueAutoLoad,
                    c.Subtitle, c.DeliveryComment, c.DeliveryControl, c.DateCreated
             from djmdContent c
             left join djmdArtist ar on ar.ID = c.ArtistID
             left join djmdAlbum al on al.ID = c.AlbumID
             left join djmdArtist aa on aa.ID = al.AlbumArtistID
             left join djmdArtist orig on orig.ID = c.OrgArtistID
             left join djmdGenre g on g.ID = c.GenreID
             left join djmdLabel l on l.ID = c.LabelID
             left join djmdArtist rm on rm.ID = c.RemixerID
             left join djmdArtist cp on cp.ID = c.ComposerID
             left join djmdKey k on k.ID = c.KeyID
             left join djmdColor co on co.ID = c.ColorID
             where coalesce(c.rb_local_deleted, 0) = 0",
        )?;
        let mut rows = st.query([])?;
        let s = |r: &rusqlite::Row, i: usize| -> rusqlite::Result<String> { Ok(r.get::<_, Option<String>>(i)?.unwrap_or_default()) };
        let n = |r: &rusqlite::Row, i: usize| -> rusqlite::Result<i64> { Ok(r.get::<_, Option<i64>>(i)?.unwrap_or(0)) };
        while let Some(r) = rows.next()? {
            let id = s(r, 0)?;
            let anlz = s(r, 19)?;
            let grid = if anlz.is_empty() { Vec::new() } else { grid(share, &anlz) };
            tracks.push(RbTrack {
                location: PathBuf::from(s(r, 1)?),
                title: s(r, 2)?,
                artist: s(r, 3)?,
                album: s(r, 4)?,
                genre: s(r, 5)?,
                label: s(r, 6)?,
                remixer: s(r, 7)?,
                composer: s(r, 8)?,
                comment: s(r, 9)?,
                key: s(r, 10)?,
                year: n(r, 11)?.clamp(0, 9999) as u16,
                track_number: n(r, 12)?.max(0) as u32,
                disc_number: n(r, 13)?.clamp(0, 999) as u16,
                bpm: n(r, 14)? as f32 / 100.0,
                duration_s: n(r, 15)? as f32,
                rating: n(r, 16)?.clamp(0, 5) as u8,
                color: n(r, 17)?.clamp(0, 8) as u8,
                date_added: s(r, 18)?,
                album_artist: s(r, 20)?,
                original_artist: s(r, 21)?,
                lyricist: s(r, 22)?,
                release_date: s(r, 23)?,
                dj_play_count: n(r, 24)?.clamp(0, u32::MAX.into()) as u32,
                hot_cue_auto_load: s(r, 25)?.eq_ignore_ascii_case("on"),
                // These three associations are tentative. Keep them out of the writer.
                mix_name: s(r, 26)?,
                message: s(r, 27)?,
                publish_track_info: s(r, 28)?.eq_ignore_ascii_case("on"),
                date_created: s(r, 29)?,
                grid,
                cues: cues.remove(&id).unwrap_or_default(),
                my_tags: track_tags.remove(&id).unwrap_or_default(),
                auto_gain: gains.get(&id).copied(),
                id,
            });
        }
    }
    // The playlist tree: Attribute 0 playlist, 1 folder, 4 intelligent playlist; others (rekordbox's
    // own, e.g. the Cloud Library Sync trial list) are left out.
    let mut nodes: Vec<NodeRow> = Vec::new();
    {
        let mut st = c.prepare("select ID, coalesce(ParentID, 'root'), coalesce(Seq, 0), coalesce(Attribute, 0), coalesce(Name, ''), coalesce(ImagePath, '') from djmdPlaylist where coalesce(rb_local_deleted, 0) = 0")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let image: String = r.get(5)?;
            let artwork = (!image.is_empty()).then(|| share.join(image.trim_start_matches('/')));
            nodes.push((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, artwork));
        }
    }
    let mut entries: HashMap<String, Vec<(i64, String)>> = HashMap::new();
    {
        let mut st = c.prepare("select PlaylistID, coalesce(TrackNo, 0), ContentID from djmdSongPlaylist where coalesce(rb_local_deleted, 0) = 0")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            entries.entry(r.get(0)?).or_default().push((r.get(1)?, r.get(2)?));
        }
    }
    fn children(parent: &str, nodes: &[NodeRow], entries: &mut HashMap<String, Vec<(i64, String)>>, notes: &mut ReadNotes) -> Vec<RbNode> {
        let mut kids: Vec<&NodeRow> = nodes.iter().filter(|n| n.1 == parent).collect();
        kids.sort_by_key(|n| n.2);
        let mut out = Vec::new();
        for (id, _, _, attr, name, image) in kids {
            match attr {
                0 => {
                    let mut e = entries.remove(id).unwrap_or_default();
                    e.sort_by_key(|x| x.0);
                    out.push(RbNode { id: id.clone(), name: name.clone(), keys: e.into_iter().map(|x| x.1).collect(), artwork: image.clone(), ..Default::default() });
                }
                1 => out.push(RbNode { id: id.clone(), name: name.clone(), folder: true, children: children(id, nodes, entries, notes), ..Default::default() }),
                4 => notes.smart_playlists += 1,
                _ => {}
            }
        }
        out
    }
    let playlists = children("root", &nodes, &mut entries, &mut notes);
    let mut matching = Vec::new();
    if has("djmdRecommendLike") {
        let mut st = c.prepare("select ContentID1, ContentID2 from djmdRecommendLike where coalesce(rb_local_deleted, 0) = 0 and ContentID1 is not null and ContentID2 is not null")?;
        matching = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    }
    Ok((RbCollection { tracks, playlists, my_tags, matching }, notes))
}

/// A `djmdPlaylist` row: id, parent, place, kind, name, picture.
type NodeRow = (String, String, i64, i64, String, Option<PathBuf>);

/// The beat grid of a track's analysis file (`AnalysisDataPath` is under `share`).
pub(crate) fn grid(share: &Path, rel: &str) -> Vec<crate::analysis::GridSection> {
    let dat = share.join(rel.trim_start_matches('/'));
    let Ok(bytes) = std::fs::read(&dat) else { return Vec::new() };
    let ext = std::fs::read(dat.with_extension("EXT")).unwrap_or_default();
    let (a, _) = crate::anlz::read_device(&bytes, &ext, &[]);
    if a.beats.is_empty() {
        return Vec::new();
    }
    a.sections()
}

/// The library files' sizes and times: changes when rekordbox writes its library.
pub fn signature(loc: &Location) -> String {
    let mut out = String::new();
    for ext in ["", "-wal"] {
        let p = PathBuf::from(format!("{}{ext}", loc.db.display()));
        if let Ok(m) = std::fs::metadata(&p) {
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
            out.push_str(&format!("{}:{}:{t};", p.display(), m.len()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_decodes() {
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("aGVsbG8hIQ==").unwrap(), b"hello!!");
        assert_eq!(base64("YWJj").unwrap(), b"abc");
        assert!(base64("a$==").is_none());
    }

    #[test]
    fn the_known_dp_unwraps_to_a_passphrase() {
        let p = passphrase(REKORDBOX_DP).unwrap();
        assert!(p.len() >= 16 && p.bytes().all(|b| b.is_ascii_graphic()), "a printable passphrase");
        assert!(passphrase("AAAA").is_err(), "3 bytes are not a Blowfish block");
    }

    /// A small encrypted library with rekordbox's tables (only the columns the reader uses).
    fn fixture(dir: &Path) -> PathBuf {
        let db = dir.join("master.db");
        let c = rusqlite::Connection::open(&db).unwrap();
        c.pragma_update(None, "key", "secret").unwrap();
        c.execute_batch(
            "create table djmdContent (ID, FolderPath, Title, ArtistID, AlbumID, GenreID, LabelID, RemixerID, ComposerID, Commnt, KeyID,
                 ReleaseYear, TrackNo, DiscNo, BPM, Length, Rating, ColorID, StockDate, AnalysisDataPath, rb_local_deleted, OrgArtistID, Lyricist, ReleaseDate, DJPlayCount, HotCueAutoLoad, Subtitle, DeliveryComment, DeliveryControl, DateCreated);
             create table djmdArtist (ID, Name); create table djmdAlbum (ID, Name, AlbumArtistID); create table djmdGenre (ID, Name);
             create table djmdLabel (ID, Name); create table djmdKey (ID, ScaleName); create table djmdColor (ID, SortKey);
             create table djmdCue (ContentID, InMsec, OutMsec, Kind, ActiveLoop, Comment, rb_local_deleted, Color, ColorTableIndex);
             create table djmdPlaylist (ID, ParentID, Seq, Attribute, Name, ImagePath, rb_local_deleted);
             create table djmdSongPlaylist (PlaylistID, TrackNo, ContentID, rb_local_deleted);
             create table djmdMixerParam (ContentID, GainHigh, GainLow, rb_local_deleted);
             insert into djmdMixerParam values ('1', 16128, 0, 0), ('2', 0, 0, 0);
             insert into djmdArtist values ('a1', 'Artist'), ('a2', 'Remixer');
             insert into djmdKey values ('k1', 'Am');
             insert into djmdColor values ('c3', 3);
             insert into djmdContent values ('1', '/music/one.mp3', 'One', 'a1', null, null, null, 'a2', null, 'nice', 'k1',
                 2020, 4, 1, 12450, 301, 4, 'c3', '2024-02-23', '', 0, null, null, null, null, null, null, null, null, null);
             insert into djmdContent values ('2', '/music/two.mp3', 'Two', null, null, null, null, null, null, null, null,
                 null, null, null, 12000, 200, 0, '0', '2024-03-01', '', 0, null, null, null, null, null, null, null, null, null);
             insert into djmdContent values ('3', '/music/gone.mp3', 'Gone', null, null, null, null, null, null, null, null,
                 null, null, null, 0, 0, 0, null, null, '', 1, null, null, null, null, null, null, null, null, null);
             insert into djmdCue values ('1', 1000, -1, 0, 0, 'drop', 0, 2, 0), ('1', 2000, -1, 1, 0, '', 0, -1, 42),
                 ('1', 3000, 5000, 5, 1, 'loop', 0, 255, 0), ('1', 4000, -1, 9, 0, '', 1, null, null);
             insert into djmdPlaylist (ID, ParentID, Seq, Attribute, Name, rb_local_deleted) values ('f', 'root', 2, 1, 'Folder', 0), ('p1', 'root', 1, 0, 'First', 0),
                 ('p2', 'f', 1, 0, 'Inner', 0), ('s', 'root', 3, 4, 'Smart', 0), ('t', 'root', 4, -128, 'Trial', 0);
             insert into djmdSongPlaylist values ('p1', 2, '1', 0), ('p1', 1, '2', 0), ('p2', 1, '1', 0), ('p2', 2, '2', 1);",
        )
        .unwrap();
        db
    }

    #[test]
    fn reads_tracks_cues_and_the_playlist_tree() {
        let dir = tempfile::tempdir().unwrap();
        let db = fixture(dir.path());
        assert!(open(&db, "wrong").is_err(), "a wrong key is reported");
        let snap = open(&db, "secret").unwrap();
        let (rb, notes) = read_conn(&snap.conn, dir.path()).unwrap();

        assert_eq!(rb.tracks.len(), 2, "deleted rows are left out");
        let one = rb.tracks.iter().find(|t| t.id == "1").unwrap();
        // 0x3f000000 is 0.5; an empty one is no gain.
        assert!((one.auto_gain.unwrap() + 6.0206).abs() < 1e-3);
        assert_eq!(rb.tracks.iter().find(|t| t.id == "2").unwrap().auto_gain, None);
        assert_eq!((one.title.as_str(), one.artist.as_str(), one.remixer.as_str(), one.key.as_str()), ("One", "Artist", "Remixer", "Am"));
        assert_eq!((one.bpm, one.duration_s, one.rating, one.color, one.year, one.track_number), (124.5, 301.0, 4, 3, 2020, 4));
        assert_eq!(one.location, PathBuf::from("/music/one.mp3"));
        assert_eq!(one.date_added, "2024-02-23");
        let cues: Vec<(u32, u32, Option<u32>, bool)> = one.cues.iter().map(|c| (c.hot_cue, c.time_ms, c.loop_end_ms, c.active_loop)).collect();
        assert_eq!(cues, vec![(0, 1000, None, false), (1, 2000, None, false), (4, 3000, Some(5000), true)], "memory, A, and D as a loop");
        assert_eq!(one.cues[0].comment, "drop");
        assert_eq!(one.cues.iter().map(|c| c.color).collect::<Vec<_>>(), [3, 42, 0], "an orange memory cue, a red hot cue A");

        let names: Vec<&str> = rb.playlists.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["First", "Folder"], "in rekordbox's order; intelligent and system lists left out");
        assert_eq!(rb.playlists[0].keys, ["2", "1"], "tracks in the playlist's order");
        assert!(rb.playlists[1].folder);
        assert_eq!(rb.playlists[1].children[0].keys, ["1"]);
        assert_eq!(notes.smart_playlists, 1);
    }
}
