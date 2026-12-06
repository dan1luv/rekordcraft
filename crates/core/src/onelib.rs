//! `exportLibrary.db`: the device library rekordbox 7 writes for newer players (CDJ-3000X,
//! XDJ-AZ, OPUS-QUAD, OMNIS-DUO…), next to `export.pdb` for older ones. An SQLite database
//! encrypted with SQLCipher 4 (default settings) under one fixed key; rekordbox writes the
//! same database a second time as `exportSyncCore.db`.
//!
//! Tables, columns and the fixed rows below were measured on rekordbox 7.3.0's own exports.
//! The key is the one published by the pyrekordbox project (`onelibrary`).

use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use std::path::Path;

use crate::pdb::{Database, ExtDatabase};

const KEY: &str = "r8gddnr4k847830ar6cqzbkk0el6qytmb3trbbx805jm74vez64i5o8fnrqryqls";
const SCHEMA: &str = include_str!("../assets/pioneer/onelibrary.sql");

/// Bits rekordbox sets for a track analysed with a constant beat grid.
const ANALYSED_BITS: i64 = 57;
/// Same value on every track rekordbox 7.3 exports.
const CONTENT_LINK: i64 = 788_224;

/// The player's browse menus (`menuItem`): (kind, name). Names are wrapped in U+FFFA/U+FFFB,
/// which the players replace with their own translated labels.
const MENU_ITEMS: [(i64, &str); 27] = [
    (128, "GENRE"),
    (129, "ARTIST"),
    (130, "ALBUM"),
    (131, "TRACK"),
    (133, "BPM"),
    (134, "RATING"),
    (135, "YEAR"),
    (136, "REMIXER"),
    (137, "LABEL"),
    (138, "ORIGINAL ARTIST"),
    (139, "KEY"),
    (141, "CUE"),
    (142, "COLOR"),
    (146, "TIME"),
    (147, "BITRATE"),
    (148, "FILE NAME"),
    (132, "PLAYLIST"),
    (152, "HOT CUE BANK"),
    (149, "HISTORY"),
    (145, "SEARCH"),
    (150, "COMMENTS"),
    (140, "DATE ADDED"),
    (151, "DJ PLAY COUNT"),
    (144, "FOLDER"),
    (161, "DEFAULT"),
    (162, "ALPHABET"),
    (170, "MATCHING"),
];

/// Top-level browse categories: (category id, menu item id, order, visible).
const CATEGORIES: [(i64, i64, i64, i64); 22] = [
    (1, 1, 0, 0),
    (2, 2, 1, 1),
    (3, 3, 2, 1),
    (4, 4, 3, 1),
    (5, 17, 5, 1),
    (6, 5, 0, 0),
    (7, 6, 0, 0),
    (8, 7, 0, 0),
    (9, 8, 0, 0),
    (10, 9, 0, 0),
    (11, 10, 0, 0),
    (12, 11, 4, 1),
    (15, 13, 0, 0),
    (17, 24, 9, 1),
    (18, 20, 7, 1),
    (19, 14, 0, 0),
    (20, 15, 0, 0),
    (21, 16, 0, 0),
    (22, 19, 6, 1),
    (23, 18, 0, 0),
    (26, 27, 8, 1),
    (27, 22, 10, 1),
];

/// Sort orders: (sort id, menu item id, order, visible, selected as sub column).
const SORTS: [(i64, i64, i64, i64, i64); 17] = [
    (0, 25, 1, 1, 0),
    (1, 26, 2, 1, 0),
    (2, 2, 3, 1, 0),
    (3, 3, 4, 1, 0),
    (4, 5, 5, 1, 0),
    (5, 6, 6, 1, 0),
    (6, 1, 0, 0, 0),
    (7, 21, 0, 0, 0),
    (8, 14, 0, 0, 0),
    (9, 8, 0, 0, 0),
    (10, 9, 0, 0, 0),
    (11, 10, 0, 0, 0),
    (12, 11, 7, 1, 0),
    (13, 15, 0, 0, 0),
    (15, 13, 0, 0, 0),
    (16, 23, 0, 0, 0),
    (17, 22, 0, 0, 0),
];

const COLORS: [&str; 8] = ["Pink", "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple"];

/// An id of 0 is "none": rekordbox stores NULL there.
fn opt(id: u32) -> Option<i64> {
    (id != 0).then_some(i64::from(id))
}

/// A stable number standing for this library in `masterDbId` / `myTagMasterDBID`.
fn master_db_id() -> i64 {
    i64::from(b"rekordcraft".iter().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(*b)).wrapping_mul(0x0100_0193)) >> 1)
}

fn fill(c: &Connection, db: &Database, ext: &ExtDatabase) -> rusqlite::Result<()> {
    c.execute_batch(SCHEMA)?;
    let master = master_db_id();

    for (id, name) in &db.genres {
        c.execute("insert into genre values (?1, ?2)", params![id, name])?;
    }
    for (id, name) in &db.artists {
        c.execute("insert into artist values (?1, ?2, NULL)", params![id, name])?;
    }
    for (id, (name, artist)) in &db.albums {
        c.execute("insert into album values (?1, ?2, ?3, NULL, 0, NULL)", params![id, name, opt(*artist)])?;
    }
    for (id, name) in &db.labels {
        c.execute("insert into label values (?1, ?2)", params![id, name])?;
    }
    for (id, name) in &db.keys {
        c.execute("insert into key values (?1, ?2)", params![id, name])?;
    }
    for (i, name) in COLORS.iter().enumerate() {
        c.execute("insert into color values (?1, ?2)", params![i as i64 + 1, name])?;
    }
    for (id, path) in &db.artwork {
        c.execute("insert into image values (?1, ?2)", params![id, path])?;
    }

    let mut tracks: Vec<_> = db.tracks.iter().collect();
    tracks.sort_by_key(|t| t.id);
    for t in &tracks {
        c.execute(
            "insert into content values (?1, ?2, NULL, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, ?12, ?13, ?14, ?15, ?16, ?17, \
             ?18, ?19, ?20, ?21, ?22, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, 1, 1, '', ?32, ?33, ?34, ?35, ?36, 0, \
             NULL, NULL, NULL)",
            params![
                t.id,
                t.title,
                t.mix_name,
                t.tempo,
                t.duration_s,
                t.track_number,
                t.disc_number,
                opt(t.artist_id),
                opt(t.remixer_id),
                opt(t.original_artist_id),
                opt(t.composer_id),
                opt(t.album_id),
                opt(t.genre_id),
                opt(t.label_id),
                opt(t.key_id),
                i64::from(t.color_id),
                opt(t.artwork_id),
                t.comment,
                t.rating,
                t.year,
                t.release_date,
                t.date_added,
                t.file_path,
                t.filename,
                t.file_size,
                t.file_type,
                t.bitrate,
                t.sample_depth,
                t.sample_rate,
                t.isrc,
                t.play_count,
                master,
                t.id,
                t.analyze_path,
                ANALYSED_BITS,
                CONTENT_LINK,
            ],
        )?;
    }

    for p in &db.playlists {
        c.execute(
            "insert into playlist values (?1, ?2, ?3, NULL, ?4, ?5)",
            params![p.id, p.sort_order, p.name, i64::from(p.is_folder), p.parent_id],
        )?;
        for (i, tid) in p.track_ids.iter().enumerate() {
            c.execute("insert into playlist_content values (?1, ?2, ?3)", params![p.id, tid, i as i64 + 1])?;
        }
    }

    for (i, (id, name, tids)) in db.history.iter().enumerate() {
        c.execute("insert into history values (?1, ?2, ?3, 0, 0)", params![id, i as i64, name])?;
        for (k, tid) in tids.iter().enumerate() {
            c.execute("insert into history_content values (?1, ?2, ?3)", params![id, tid, k as i64 + 1])?;
        }
    }

    // Hot cue bank lists: each slot is a row of `cue`.
    for pt in &db.bank_points {
        let in_ms = i64::from(pt.in_ms);
        let (kind, out_us, out_150) = match pt.out_ms {
            Some(o) => (4, i64::from(o) * 1000, i64::from(o) * 150 / 1000),
            None => (0, -1, -1),
        };
        c.execute(
            "insert into cue values (?1, ?2, ?3, 0, '', 0, 0, 0, ?4, ?5, ?6, ?7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)",
            params![pt.id, pt.track_id, kind, in_ms * 1000, out_us, in_ms * 150 / 1000, out_150],
        )?;
    }
    for b in &db.hot_cue_banks {
        c.execute("insert into hotCueBankList values (?1, ?2, ?3, NULL, 0, 0)", params![b.id, b.sort_order, b.name])?;
        for (i, (_, point)) in b.entries.iter().enumerate() {
            c.execute("insert into hotCueBankList_cue values (?1, ?2, ?3)", params![b.id, point, i as i64 + 1])?;
        }
    }

    for (i, (kind, name)) in MENU_ITEMS.iter().enumerate() {
        c.execute("insert into menuItem values (?1, ?2, ?3)", params![i as i64 + 1, kind, format!("\u{fffa}{name}\u{fffb}")])?;
    }
    for (id, item, order, visible) in CATEGORIES {
        c.execute("insert into category values (?1, ?2, ?3, ?4)", params![id, item, order, visible])?;
    }
    for (id, item, order, visible, sub) in SORTS {
        c.execute("insert into sort values (?1, ?2, ?3, ?4, ?5)", params![id, item, order, visible, sub])?;
    }

    for (i, cat) in ext.categories.iter().enumerate() {
        c.execute("insert into myTag values (?1, ?2, ?3, 1, 0)", params![cat.id, i as i64, cat.name])?;
        for (k, (tag, name)) in cat.tags.iter().enumerate() {
            c.execute("insert into myTag values (?1, ?2, ?3, 0, ?4)", params![tag, k as i64 + 1, name, cat.id])?;
        }
    }
    for (track, tag) in &ext.track_tags {
        c.execute("insert into myTag_content values (?1, ?2)", params![tag, track])?;
    }

    c.execute(
        "insert into property values ('', '1000', ?1, ?2, 0, ?3, 'rekordbox', '70300')",
        params![tracks.len() as i64, db.today, master],
    )?;
    Ok(())
}

/// The device library as file bytes. SQLite is run on a local temporary file: on a drive's
/// exFAT or FAT32 it fails ("database file has moved", the inodes are not stable).
pub fn build(db: &Database, ext: &ExtDatabase) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir().context("temporary folder for the device library")?;
    let tmp = dir.path().join("exportLibrary.db");
    {
        let c = Connection::open(&tmp).with_context(|| format!("create {}", tmp.display()))?;
        c.pragma_update(None, "key", KEY)?;
        c.execute_batch("begin")?;
        fill(&c, db, ext).context("fill device library")?;
        c.execute_batch("commit")?;
        // rekordbox leaves its device libraries in WAL mode, checkpointed and closed.
        c.pragma_update(None, "journal_mode", "wal")?;
    }
    Ok(std::fs::read(&tmp)?)
}

/// Put a built library at `path` on the drive (via a temporary file next to it).
pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    // A journal left by whoever wrote the old library (rekordbox opening the drive leaves
    // `-wal`/`-shm`) would be replayed onto the new file and corrupt it.
    for ext in ["-wal", "-shm", "-journal"] {
        let mut p = path.as_os_str().to_owned();
        p.push(ext);
        let _ = std::fs::remove_file(p);
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Open a device library for reading (tests and the export check).
pub fn open(path: &Path) -> Result<Connection> {
    let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    c.pragma_update(None, "key", KEY)?;
    c.query_row("select count(*) from sqlite_master", [], |r| r.get::<_, i64>(0)).context("device library key")?;
    Ok(c)
}
