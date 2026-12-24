//! `exportLibrary.db`: the device library rekordbox 7 writes for newer players (CDJ-3000X,
//! XDJ-AZ, OPUS-QUAD, OMNIS-DUO…), next to `export.pdb` for older ones. An SQLite database
//! encrypted with SQLCipher 4 (default settings) under one fixed key; rekordbox writes the
//! same database a second time as `exportSyncCore.db`.
//!
//! Tables, columns and the fixed rows below were measured on rekordbox 7.3.0's own exports.
//! The key is the one published by the pyrekordbox project (`onelibrary`).

use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use std::collections::HashMap;
use std::path::Path;

use crate::device_settings::Menu;
use crate::pdb::{Database, ExtDatabase, MENU17, MENU18};

const KEY: &str = "r8gddnr4k847830ar6cqzbkk0el6qytmb3trbbx805jm74vez64i5o8fnrqryqls";
const SCHEMA: &str = include_str!("../assets/pioneer/onelibrary.sql");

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

/// An id of 0 is "none": rekordbox stores NULL there.
fn opt(id: u32) -> Option<i64> {
    (id != 0).then_some(i64::from(id))
}

/// The number standing for this library in `masterDbId` / `myTagMasterDBID`.
fn master_db_id() -> i64 {
    i64::from(crate::pdb::MASTER_DB_ID)
}

fn fill(c: &Connection, db: &Database, ext: &ExtDatabase, menu: &Menu) -> rusqlite::Result<()> {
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
    for (i, name) in menu.colors.iter().enumerate() {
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
                i64::from(crate::pdb::ANALYSED_BITS),
                CONTENT_LINK,
            ],
        )?;
    }

    for p in &db.playlists {
        c.execute(
            "insert into playlist values (?1, ?2, ?3, ?4, ?5, ?6)",
            params![p.id, p.sort_order, p.name, opt(p.artwork_id), i64::from(p.is_folder), p.parent_id],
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
        c.execute(
            "insert into hotCueBankList values (?1, ?2, ?3, ?4, ?5, ?6)",
            params![b.id, b.sort_order, b.name, opt(b.artwork_id), i64::from(b.is_folder), b.parent_id],
        )?;
        for (slot, _, point) in &b.entries {
            c.execute("insert into hotCueBankList_cue values (?1, ?2, ?3)", params![b.id, point, slot])?;
        }
    }

    for (i, (kind, name)) in MENU_ITEMS.iter().enumerate() {
        c.execute("insert into menuItem values (?1, ?2, ?3)", params![i as i64 + 1, kind, format!("\u{fffa}{name}\u{fffb}")])?;
    }
    let rank = |list: &[u16], item| list.iter().position(|&id| id == item).map_or(0, |i| i + 1);
    for [item, id, ..] in MENU17 {
        let order = rank(&menu.categories, item);
        c.execute("insert into category values (?1, ?2, ?3, ?4)", params![id, item, order, order != 0])?;
    }
    for [item, id, ..] in MENU18 {
        let order = rank(&menu.sorts, item);
        c.execute("insert into sort values (?1, ?2, ?3, ?4, ?5)", params![id, item, order, order != 0, menu.column == Some(item)])?;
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
        "insert into property values (?4, '1000', ?1, ?2, ?5, ?3, 'rekordbox', '70300')",
        params![tracks.len() as i64, db.today, master, menu.name, menu.background],
    )?;
    Ok(())
}

/// The device library as file bytes. SQLite is run on a local temporary file: on a drive's
/// exFAT or FAT32 it fails ("database file has moved", the inodes are not stable).
pub fn build(db: &Database, ext: &ExtDatabase) -> Result<Vec<u8>> {
    build_with_menu(db, ext, &Menu::default())
}

pub(crate) fn build_with_menu(db: &Database, ext: &ExtDatabase, menu: &Menu) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir().context("temporary folder for the device library")?;
    let tmp = dir.path().join("exportLibrary.db");
    {
        let c = Connection::open(&tmp).with_context(|| format!("create {}", tmp.display()))?;
        c.pragma_update(None, "key", KEY)?;
        c.execute_batch("begin")?;
        fill(&c, db, ext, menu).context("fill device library")?;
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
    crate::durable::write(path, bytes).with_context(|| format!("write {}", path.display()))
}

/// Copy a device library and its journal from the drive into `dir`: even a read-only
/// connection may leave a `-shm` file beside a WAL database, and the drive stays untouched.
fn snapshot(path: &Path, dir: &Path) -> Result<std::path::PathBuf> {
    let copy = dir.join("exportLibrary.db");
    std::fs::copy(path, &copy).with_context(|| format!("copy {}", path.display()))?;
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let wal = std::path::PathBuf::from(wal);
    if wal.is_file() {
        std::fs::copy(&wal, dir.join("exportLibrary.db-wal"))?;
    }
    Ok(copy)
}

/// The device name and background colour (0 default, 1..8 Pink..Purple) of a device library:
/// what rekordbox 7 shows as the drive's name and «Цвет фона».
pub(crate) fn read_property(path: &Path) -> Result<(String, u8)> {
    let dir = tempfile::tempdir()?;
    let c = open(&snapshot(path, dir.path())?)?;
    let (name, color): (Option<String>, Option<i64>) =
        c.query_row("select deviceName, backGroundColorType from property", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok((name.unwrap_or_default(), u8::try_from(color.unwrap_or(0)).ok().filter(|c| *c <= 8).unwrap_or(0)))
}

/// Rating, colour and comment of each track of a device library, by its path on the drive.
pub(crate) fn track_info(path: &Path) -> Result<HashMap<String, (u8, u8, String)>> {
    let dir = tempfile::tempdir()?;
    let c = open(&snapshot(path, dir.path())?)?;
    let mut st = c.prepare("select path, coalesce(rating, 0), coalesce(color_id, 0), coalesce(djComment, '') from content where path is not null")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Pictures in a device library, by the folders above their list and its name: the paths on the drive.
pub(crate) type Pictures = HashMap<(Vec<String>, String), String>;

/// The pictures of the playlists and of the hot cue bank lists.
pub(crate) fn list_artwork(path: &Path) -> Result<[Pictures; 2]> {
    let dir = tempfile::tempdir()?;
    let c = open(&snapshot(path, dir.path())?)?;
    Ok([tree_artwork(&c, "playlist")?, tree_artwork(&c, "hotCueBankList")?])
}

fn tree_artwork(c: &Connection, table: &str) -> Result<Pictures> {
    let mut st = c.prepare(&format!(
        "select p.{table}_id, coalesce(p.{table}_id_parent, 0), coalesce(p.name, ''), i.path from {table} p left join image i on i.image_id = p.image_id"
    ))?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?;
    let nodes: HashMap<i64, (i64, String, Option<String>)> = rows.collect::<rusqlite::Result<_>>()?;
    let mut out = HashMap::new();
    for (parent, name, image) in nodes.values() {
        let Some(image) = image.clone().filter(|p| !p.is_empty()) else { continue };
        let (mut folder, mut up) = (Vec::new(), *parent);
        while let Some((next, name, _)) = nodes.get(&up).filter(|_| folder.len() < nodes.len()) {
            folder.push(name.clone());
            up = *next;
        }
        folder.reverse();
        out.insert((folder, name.clone()), image);
    }
    Ok(out)
}

/// The bytes of the device library at `path` with a new name and background colour, its
/// journal folded in. Worked on a local copy, as SQLite cannot work on the drive itself.
pub(crate) fn with_property(path: &Path, name: &str, color: u8) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let copy = snapshot(path, dir.path())?;
    {
        let c = Connection::open(&copy)?;
        c.pragma_update(None, "key", KEY)?;
        c.execute("update property set deviceName = ?1, backGroundColorType = ?2", params![name, color])?;
        c.query_row("pragma wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    }
    Ok(std::fs::read(&copy)?)
}

/// Open a device library for reading (tests and the export check).
pub fn open(path: &Path) -> Result<Connection> {
    let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    c.pragma_update(None, "key", KEY)?;
    c.query_row("select count(*) from sqlite_master", [], |r| r.get::<_, i64>(0)).context("device library key")?;
    Ok(c)
}
