//! Per-drive preferences. DEVSETTING offsets and validation follow rbxport,
//! crates/rbl-devices/src/settings.rs (Copyright 2026 Chris Le, GPL-2.0-or-later).
pub mod fields;
pub mod jog;
mod menu;
pub use menu::Menu;

use crate::export::{crc16_xmodem, DeviceManifest, PlayerSettings, MANIFEST, PDB, SETTINGS_FILES};
use crate::pdb::{COLUMNS, MENU17, MENU18};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceSettings {
    pub menu: Menu,
    // Older manifests stored the Basic selection outside the DAT values.
    #[serde(default, rename = "basic_phrase", skip_serializing)]
    legacy_phrase: bool,
    // Only documented offsets are ever applied, including when reading untrusted JSON.
    values: BTreeMap<usize, u8>,
    #[serde(skip)]
    pub image: Option<Vec<u8>>,
}

pub fn items(sort: bool) -> impl Iterator<Item = (u16, &'static str)> {
    let table: &[[u16; 4]] = if sort { &MENU18 } else { &MENU17 };
    COLUMNS
        .iter()
        .filter(move |(id, _, _)| table.iter().any(|r| r[0] == *id))
        .map(|&(id, _, name)| {
            (
                id,
                if id == 26 {
                    "ALPHABET/TRACK NAME"
                } else {
                    name
                },
            )
        })
}

fn offsets(file: usize) -> impl Iterator<Item = usize> {
    [9, 10, 12, 13, 14, 15]
        .into_iter()
        .filter(move |_| file == 0)
        .chain(
            fields::FIELDS
                .iter()
                .filter(move |f| f.file == file)
                .map(|f| f.offset),
        )
}
fn valid(file: usize, at: usize, v: u8) -> bool {
    if file == 0 {
        return if at == 10 {
            matches!(v, 1 | 3 | 4)
        } else {
            matches!(v, 1 | 2)
        };
    }
    fields::FIELDS
        .iter()
        .any(|f| f.file == file && f.offset == at && f.options.iter().any(|o| o.1 == v))
}
fn checksum(i: usize, b: &[u8]) -> [u8; 2] {
    crc16_xmodem(&b[if i == 1 { 0 } else { 104 }..b.len() - 4]).to_le_bytes()
}
fn dat(root: &Path, i: usize) -> Result<Vec<u8>> {
    let (name, stock) = SETTINGS_FILES[i];
    let path = root.join("PIONEER").join(name);
    if !path.try_exists()? {
        return Ok(stock.to_vec());
    }
    ensure!(
        path.metadata()?.len() == stock.len() as u64,
        "Unexpected size of {name}"
    );
    let b = fs::read(path)?;
    ensure!(
        b.len() == stock.len()
            && b[..4] == stock[..4]
            && b[100..104] == stock[100..104]
            && b[b.len() - 4..b.len() - 2] == checksum(i, &b),
        "Invalid header or CRC in {name}"
    );
    Ok(b)
}

// Even a read-only SQLite connection may create -shm beside a WAL database.
// Keep the original volume untouched, including when a live WAL exists.
fn library_categories(root: &Path) -> Result<Vec<u16>> {
    let path = root.join(PDB).with_file_name("exportLibrary.db");
    ensure!(path.is_file(), "No OneLibrary");
    let temp = tempfile::tempdir()?;
    let snapshot = temp.path().join("exportLibrary.db");
    fs::copy(&path, &snapshot)?;
    let wal = path.with_extension("db-wal");
    if wal.try_exists()? {
        fs::copy(wal, snapshot.with_extension("db-wal"))?;
    }
    let db = crate::onelib::open(&snapshot)?;
    let mut query = db.prepare(
        "SELECT menuItem_id FROM category WHERE isVisible=1 ORDER BY sequenceNo LIMIT 23",
    )?;
    let ids = query
        .query_map([], |r| r.get::<_, u16>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    ensure!(
        [4, 17, 19, 20, 24].iter().all(|i| ids.contains(i))
            && ids
                .iter()
                .enumerate()
                .all(|(i, id)| !ids[..i].contains(id) && MENU17.iter().any(|r| r[0] == *id)),
        "Invalid categories"
    );
    Ok(ids)
}

impl DeviceSettings {
    pub fn value(&self, file: usize, offset: usize) -> u8 {
        self.values
            .get(&(file * 256 + offset))
            .copied()
            .unwrap_or_default()
    }
    pub fn set(&mut self, file: usize, offset: usize, v: u8) {
        if valid(file, offset, v) && offsets(file).any(|at| at == offset) {
            self.values.insert(file * 256 + offset, v);
        }
    }
    pub fn mic_echo(&self) -> [u8; 2] {
        [self.value(1, 28), self.value(1, 29)]
    }
    pub fn set_mic_echo(&mut self, pair: [u8; 2]) {
        if fields::MIC_ECHO_BEATS.iter().any(|&(_, v)| v == pair) {
            self.values.insert(256 + 28, pair[0]);
            self.values.insert(256 + 29, pair[1]);
        }
    }
    pub fn apply_defaults(&mut self, p: &PlayerSettings) {
        self.set(0, 10, [1, 3, 4][p.waveform_color.min(2) as usize]);
        self.set(0, 12, 1 + u8::from(p.key_alphanumeric));
        self.set(0, 13, 1 + u8::from(p.waveform_left));
        self.set(3, 4, 0x80 + u8::from(p.divisions_phrase));
    }
    /// The same factory values as a new drive, without touching the filesystem.
    pub fn factory() -> Self {
        let mut settings = Self::default();
        for (i, (_, stock)) in SETTINGS_FILES.iter().enumerate() {
            for at in offsets(i).chain([28, 29].into_iter().filter(|_| i == 1)) {
                settings.values.insert(i * 256 + at, stock[104 + at]);
            }
        }
        settings
    }

    pub fn load(root: &Path, defaults: Option<&PlayerSettings>) -> Result<Self> {
        Self::load_with_template(root, defaults, None)
    }

    pub fn load_with_template(root: &Path, defaults: Option<&PlayerSettings>, template: Option<&Self>) -> Result<Self> {
        ensure!(root.is_dir(), "Device unavailable");
        let saved = DeviceManifest::read(root)?.and_then(|m| m.settings);
        let new_drive = saved.is_none();
        let mut s = saved.unwrap_or_default();
        if new_drive {
            if let Some(t) = template {
                // A drive's existing DAT files take precedence below. Never copy a
                // device name, colors, artwork or undocumented bytes from preferences.
                if !root.join(PDB).try_exists()? && !root.join(PDB).with_file_name("exportLibrary.db").try_exists()? {
                    s.menu.categories.clone_from(&t.menu.categories);
                    s.menu.sorts.clone_from(&t.menu.sorts);
                    s.menu.column = t.menu.column;
                }
                for f in fields::FIELDS {
                    s.set(f.file, f.offset, t.value(f.file, f.offset));
                }
                s.set_mic_echo(t.mic_echo());
            }
            if let Some(p) = defaults {
                s.apply_defaults(p)
            }
        }
        for (i, (name, _)) in SETTINGS_FILES.iter().enumerate() {
            let bytes = dat(root, i)?;
            let exists = root.join("PIONEER").join(name).try_exists()?;
            let echo = [28, 29].into_iter().filter(|_| i == 1);
            for at in offsets(i).chain(echo) {
                let key = i * 256 + at;
                if exists || !s.values.contains_key(&key) {
                    s.values.insert(key, bytes[104 + at]);
                }
            }
        }
        if std::mem::take(&mut s.legacy_phrase) && s.value(0, 14) == 0 {
            s.set(0, 14, 2);
        }
        if root.join(PDB).try_exists()? {
            s.menu = Menu::read(&fs::read(root.join(PDB))?)?;
        }
        // rekordbox 7 shows the name and background colour kept in the OneLibrary; the copy
        // in export.pdb can differ from it.
        let library = root.join(PDB).with_file_name("exportLibrary.db");
        if library.is_file() {
            if let Ok((name, color)) = crate::onelib::read_property(&library) {
                s.menu.name = name;
                s.menu.background = color;
            }
        }
        // A local Save updates DeviceSQL immediately, OneLibrary at next export.
        if new_drive {
            if let Ok(categories) = library_categories(root) {
                s.menu.categories = categories;
            }
        }
        let path = root.join(jog::PATH);
        if path.try_exists()? {
            ensure!(
                path.metadata()?.len() <= 4 * 1024 * 1024,
                "Oversized jog image"
            );
            let bytes = fs::read(path)?;
            jog::validate(&bytes)?;
            s.image = Some(bytes);
        }
        Ok(s)
    }

    /// The master tables are library-wide defaults. Only use them for a known
    /// device without its own menu. The SQL connection is to a temporary copy.
    pub fn use_library_menu(&mut self, name: &str) -> Result<()> {
        let Some(loc) = crate::masterdb::locate() else {
            return Ok(());
        };
        let db = crate::masterdb::open(&loc.db, &loc.passphrase)?;
        if !db.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM djmdDevice WHERE Name=? AND rb_local_deleted=0)",
            [name],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(());
        }
        let active = |table: &str| -> Result<Vec<u16>> {
            let mut stmt = db.conn.prepare(&format!(
                "SELECT CAST(m.ID AS INTEGER) FROM {table} c
                 JOIN djmdMenuItems m ON m.ID=c.MenuItemID
                 WHERE c.rb_local_deleted=0 AND m.rb_local_deleted=0
                   AND (c.Disable & 1)=0 ORDER BY c.Seq"
            ))?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        };
        let mut menu = self.menu.clone();
        menu.categories = active("djmdCategory")?;
        menu.sorts = active("djmdSort")?;
        menu.patch(&mut crate::pdb::Database::default().to_bytes())?;
        self.menu = menu;
        Ok(())
    }

    fn changes(&self, root: &Path, previous: Option<&Self>) -> Result<Vec<Change>> {
        let mut changes = vec![];
        for (i, (name, _)) in SETTINGS_FILES.iter().enumerate() {
            let edited = |at| previous.is_none_or(|old| old.value(i, at) != self.value(i, at));
            let echo_changed = i == 1 && (edited(28) || edited(29));
            if !echo_changed && !offsets(i).any(edited) {
                continue;
            }
            let path = root.join("PIONEER").join(name);
            let mut b = dat(root, i)?;
            let missing = !path.try_exists()?;
            let mut changed = missing;
            for at in offsets(i).filter(|&at| missing || edited(at)) {
                if let Some(&v) = self.values.get(&(i * 256 + at)) {
                    if valid(i, at, v) && v != b[104 + at] {
                        b[104 + at] = v;
                        changed = true;
                    }
                }
            }
            if echo_changed || (i == 1 && missing) {
                let pair = self.mic_echo();
                let bytes = &mut b[104 + 28..104 + 30];
                if fields::MIC_ECHO_BEATS.iter().any(|&(_, v)| v == pair) && bytes != pair {
                    bytes.copy_from_slice(&pair);
                    changed = true;
                }
            }
            if changed {
                let crc = checksum(i, &b);
                let end = b.len() - 4;
                b[end..end + 2].copy_from_slice(&crc);
                changes.push((path, Some(b)));
            }
        }
        Ok(changes)
    }
    pub(crate) fn write_dat(&self, root: &Path) -> Result<()> {
        publish(root, self.changes(root, None)?)
    }

    /// On a populated device a player adjustment must not rewrite the browse
    /// menu (OneLibrary and DeviceSQL can legitimately have different lists).
    pub fn save_edit(&self, root: &Path, previous: &Self) -> Result<()> {
        let _lock = write_lock(root);
        if self.menu != previous.menu
            || self.image != previous.image
            || !root.join(PDB).try_exists()?
        {
            return self.save_unlocked(root);
        }
        let mut changes = self.changes(root, Some(previous))?;
        // A drive without saved settings will import the DAT values on export.
        if let Some(mut manifest) = DeviceManifest::read(root)?.filter(|m| m.settings.is_some()) {
            manifest.settings = Some(self.clone());
            changes.push((
                root.join(MANIFEST),
                Some(serde_json::to_vec_pretty(&manifest)?),
            ));
        }
        publish(root, changes)
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        let _lock = write_lock(root);
        self.save_unlocked(root)
    }

    /// Put the name and background colour into the drive's OneLibrary files as well, where
    /// rekordbox 7 reads them; their journals go, as they are folded into the new files.
    fn library_changes(&self, root: &Path) -> Result<Vec<Change>> {
        let mut changes = vec![];
        for name in ["exportLibrary.db", "exportSyncCore.db"] {
            let path = root.join(PDB).with_file_name(name);
            if !path.is_file() {
                continue;
            }
            if crate::onelib::read_property(&path)? == (self.menu.name.clone(), self.menu.background) {
                continue;
            }
            let bytes = crate::onelib::with_property(&path, &self.menu.name, self.menu.background)?;
            // The old journal goes first, or it could be replayed onto the new file.
            for ext in ["-wal", "-shm"] {
                let mut j = path.clone().into_os_string();
                j.push(ext);
                let j = PathBuf::from(j);
                if j.exists() {
                    changes.push((j, None));
                }
            }
            changes.push((path, Some(bytes)));
        }
        Ok(changes)
    }

    fn save_unlocked(&self, root: &Path) -> Result<()> {
        ensure!(root.is_dir(), "Device unavailable");
        let mut changes = self.changes(root, None)?;
        let mut m = DeviceManifest::read(root)?.unwrap_or_else(|| DeviceManifest {
            settings_only: true,
            ..Default::default()
        });
        let path = root.join(PDB);
        if !path.try_exists()? {
            // Validate the draft even before the first track export.
            self.menu
                .patch(&mut crate::pdb::Database::default().to_bytes())?;
        } else {
            let mut pdb = fs::read(&path)?;
            if self.menu != Menu::read(&pdb)? {
                self.menu.patch(&mut pdb)?;
                ensure!(
                    Menu::read(&pdb)? == self.menu,
                    "Device menu did not round-trip"
                );
                changes.push((path, Some(pdb)));
            }
        }
        changes.extend(self.library_changes(root)?);
        let path = root.join(jog::PATH);
        if let Some(bytes) = &self.image {
            jog::validate(bytes)?;
        }
        let current = if path.try_exists()? {
            ensure!(
                path.metadata()?.len() <= 4 * 1024 * 1024,
                "Oversized jog image"
            );
            Some(fs::read(&path)?)
        } else {
            None
        };
        if current != self.image {
            changes.push((path, self.image.clone()));
        }
        m.settings = Some(self.clone());
        changes.push((root.join(MANIFEST), Some(serde_json::to_vec_pretty(&m)?)));
        publish(root, changes)
    }
}

/// Settings are saved on their own thread while an export may start: the two take turns, so
/// neither writes the manifest over the other's.
pub(crate) fn write_lock(root: &Path) -> WriteLock {
    let mut busy = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    while busy.iter().any(|r| r == root) {
        busy = WRITTEN.wait(busy).unwrap_or_else(std::sync::PoisonError::into_inner);
    }
    busy.push(root.to_path_buf());
    WriteLock(root.to_path_buf())
}

/// The drives being written to.
static WRITING: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
static WRITTEN: std::sync::Condvar = std::sync::Condvar::new();

/// Held while one drive is written; other drives can be written meanwhile.
pub(crate) struct WriteLock(PathBuf);

impl Drop for WriteLock {
    fn drop(&mut self) {
        WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|r| *r != self.0);
        WRITTEN.notify_all();
    }
}

// Stage and flush all replacements first. Keep backups on the same
// volume so a failed rename (including a failed deletion) can be rolled back.
type Change = (PathBuf, Option<Vec<u8>>);
fn publish(root: &Path, changes: Vec<Change>) -> Result<()> {
    if changes.is_empty() {
        return Ok(());
    }
    ensure!(root.is_dir(), "Device unavailable");
    for dir in ["PIONEER", "PIONEER/rekordbox"] {
        ensure!(
            !root.join(dir).is_symlink(),
            "Refusing linked device directory"
        );
    }
    fs::create_dir_all(root.join("PIONEER"))?;
    let stage = tempfile::Builder::new()
        .prefix(".rekordcraft-save-")
        .tempdir_in(root)?;
    for (i, (path, data)) in changes.iter().enumerate() {
        ensure!(
            !path.is_symlink() && (!path.try_exists()? || path.is_file()),
            "Invalid target {}",
            path.display()
        );
        if let Some(bytes) = data {
            crate::durable::write(&stage.path().join(i.to_string()), bytes)?;
        }
    }
    let mut undo = vec![];
    let result = (|| -> Result<()> {
        for (i, (path, data)) in changes.iter().enumerate() {
            let backup = stage.path().join(format!("{i}.old"));
            let exists = path.try_exists()?;
            if exists {
                fs::copy(path, &backup)?;
                fs::File::open(&backup)?.sync_all()?;
            }
            if data.is_some() {
                fs::rename(stage.path().join(i.to_string()), path)?;
            } else if exists {
                fs::remove_file(path)?;
            }
            undo.push((path, exists.then_some(backup)));
        }
        Ok(())
    })();
    if let Err(e) = result {
        let mut failed = false;
        for (path, backup) in undo.into_iter().rev() {
            if let Some(b) = backup {
                failed |= fs::rename(b, path).is_err();
            } else if path.exists() {
                failed |= fs::remove_file(path).is_err();
            }
        }
        if failed {
            return Err(e).context(format!("Restore backups from {}", stage.keep().display()));
        }
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use binrw::BinRead;

    #[test]
    fn one_library_categories_precede_legacy_until_local_save() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let db = crate::pdb::Database::default();
        let pdb = root.join(PDB);
        fs::create_dir_all(pdb.parent().unwrap()).unwrap();
        fs::write(&pdb, db.to_bytes()).unwrap();
        let mut menu = Menu::default();
        menu.categories.retain(|&id| id != 22);
        let path = pdb.with_file_name("exportLibrary.db");
        let bytes = crate::onelib::build_with_menu(&db, &Default::default(), &menu).unwrap();
        fs::write(&path, &bytes).unwrap();
        let mut s = DeviceSettings::load(root, None).unwrap();
        assert_eq!(s.menu.categories, menu.categories);
        assert_eq!(fs::read(&pdb).unwrap(), db.to_bytes());
        assert_eq!(fs::read_dir(pdb.parent().unwrap()).unwrap().count(), 2);
        let original = s.clone();
        s.set(0, 14, 2);
        s.save_edit(root, &original).unwrap();
        assert_eq!(fs::read(&pdb).unwrap(), db.to_bytes());
        assert_eq!(DeviceSettings::load(root, None).unwrap(), s);
        s.menu.categories.push(1);
        s.save(root).unwrap();
        assert_eq!(DeviceSettings::load(root, None).unwrap(), s);
        assert_eq!(fs::read(path).unwrap(), bytes);
    }

    #[test]
    fn background_and_name_follow_the_one_library() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let db = crate::pdb::Database::default();
        let pdb = root.join(PDB);
        fs::create_dir_all(pdb.parent().unwrap()).unwrap();
        // export.pdb says Purple, the OneLibrary (what rekordbox 7 shows) says Pink.
        let stale = Menu { background: 8, ..Default::default() };
        let mut bytes = db.to_bytes();
        stale.patch(&mut bytes).unwrap();
        fs::write(&pdb, &bytes).unwrap();
        let shown = Menu { background: 1, name: "USB".into(), ..Default::default() };
        let library = pdb.with_file_name("exportLibrary.db");
        fs::write(&library, crate::onelib::build_with_menu(&db, &Default::default(), &shown).unwrap()).unwrap();
        let mut s = DeviceSettings::load(root, None).unwrap();
        assert_eq!((s.menu.background, s.menu.name.as_str()), (1, "USB"));
        let original = s.clone();
        s.menu.background = 4;
        s.save_edit(root, &original).unwrap();
        assert_eq!(crate::onelib::read_property(&library).unwrap(), ("USB".into(), 4));
        assert_eq!(Menu::read(&fs::read(&pdb).unwrap()).unwrap().background, 4);
        assert_eq!(DeviceSettings::load(root, None).unwrap().menu.background, 4);
    }

    #[test]
    fn echo_pairs_round_trip_without_changing_other_mixer_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut s = DeviceSettings::load(root, None).unwrap();
        for (i, pair) in [
            [8, 1],
            [4, 1],
            [2, 1],
            [4, 3],
            [1, 1],
            [1, 2],
            [1, 4],
            [1, 8],
        ]
        .into_iter()
        .enumerate()
        {
            s.set_mic_echo(fields::MIC_ECHO_BEATS[i].1);
            s.save(root).unwrap();
            let b = dat(root, 1).unwrap();
            assert_eq!(&b[..132], &SETTINGS_FILES[1].1[..132]);
            assert_eq!(&b[132..134], &pair.map(|v| v | 0x80));
            assert_eq!(&b[134..156], &SETTINGS_FILES[1].1[134..156]);
            assert_eq!(DeviceSettings::load(root, None).unwrap(), s);
        }
        s.set_mic_echo([0x88, 0x88]);
        assert_eq!(s.mic_echo(), [0x81, 0x88]);
    }

    #[test]
    fn extended_device_fields_survive_without_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut s = DeviceSettings::load(root, None).unwrap();
        let changes = [(0, 14, 2), (3, 5, 0x81), (3, 6, 0x81), (1, 26, 0x81)];
        for (file, offset, value) in changes {
            s.set(file, offset, value);
        }
        s.save(root).unwrap();
        fs::remove_file(root.join(MANIFEST)).unwrap();
        for (i, (_, stock)) in SETTINGS_FILES.iter().enumerate() {
            let mut expected = stock.to_vec();
            for (file, offset, value) in changes {
                if file == i {
                    expected[104 + offset] = value;
                }
            }
            let end = expected.len() - 4;
            let crc = checksum(i, &expected);
            expected[end..end + 2].copy_from_slice(&crc);
            assert_eq!(dat(root, i).unwrap(), expected);
        }
        let back = DeviceSettings::load(root, None).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.value(3, 4), 0x81);
    }

    #[test]
    fn stock_files_change_only_requested_bytes_and_crc() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut s = DeviceSettings::load(root, None).unwrap();
        assert_eq!(fs::read_dir(root).unwrap().count(), 0);
        let edits = [(9, 2), (12, 0x82), (23, 0x80), (4, 0x80)];
        for (i, (at, v)) in edits.into_iter().enumerate() {
            s.set(i, at, v);
        }
        s.save(root).unwrap();
        for (i, (name, stock)) in SETTINGS_FILES.iter().enumerate() {
            let mut expected = stock.to_vec();
            let (at, v) = edits[i];
            expected[104 + at] = v;
            let end = expected.len() - 4;
            let crc = crc16_xmodem(&expected[if i == 1 { 0 } else { 104 }..end]);
            expected[end..end + 2].copy_from_slice(&crc.to_le_bytes());
            let actual = fs::read(root.join("PIONEER").join(name)).unwrap();
            assert_eq!(actual, expected, "{name}");
            // Older rekordcrate asserts newer reserved bytes are zero, even on stock files.
            let parse =
                |b: &[u8]| rekordcrate::setting::Setting::read(&mut std::io::Cursor::new(b));
            assert_eq!(parse(stock).is_ok(), parse(&actual).is_ok(), "{name}");
        }
        assert_eq!(DeviceSettings::load(root, None).unwrap(), s);
    }

    #[test]
    fn rekordcrate_files_remain_readable() {
        use binrw::BinWrite;
        use rekordcrate::setting::Setting;
        let dir = tempfile::tempdir().unwrap();
        let pioneer = dir.path().join("PIONEER");
        fs::create_dir(&pioneer).unwrap();
        for ((name, _), setting) in SETTINGS_FILES.iter().zip([
            Setting::default_devsetting(),
            Setting::default_djmmysetting(),
            Setting::default_mysetting(),
            Setting::default_mysetting2(),
        ]) {
            let mut cursor = std::io::Cursor::new(Vec::new());
            setting.write_args(&mut cursor, (false,)).unwrap();
            fs::write(pioneer.join(name), cursor.into_inner()).unwrap();
        }
        let mut s = DeviceSettings::load(dir.path(), None).unwrap();
        for (i, (at, v)) in [(9, 2), (12, 0x82), (23, 0x80), (4, 0x81)]
            .into_iter()
            .enumerate()
        {
            s.set(i, at, v);
        }
        s.save(dir.path()).unwrap();
        for i in 0..4 {
            Setting::read(&mut std::io::Cursor::new(dat(dir.path(), i).unwrap())).unwrap();
        }
    }

    #[test]
    fn jog_import_and_delete_touch_only_the_selected_mode() {
        // rbxport rbl-devices/src/settings.rs REAL fixture, 7.2.8.
        let mut b = SETTINGS_FILES[0].1.to_vec();
        b[68..100].fill(0);
        b[68..73].copy_from_slice(b"7.2.8");
        b[114] = 4;
        b[136..138].copy_from_slice(&0x1a8fu16.to_le_bytes());
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("PIONEER")).unwrap();
        fs::write(root.join("PIONEER/DEVSETTING.DAT"), &b).unwrap();
        let mut s = DeviceSettings::load(root, None).unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(24, 16)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        s.image = Some(jog::prepare(png.get_ref()).unwrap());
        s.set(0, 15, 2);
        s.save(root).unwrap();
        assert_eq!(DeviceSettings::load(root, None).unwrap(), s);
        let after = dat(root, 0).unwrap();
        assert_eq!(&after[..119], &b[..119]);
        assert_eq!(after[119], 2);
        assert_eq!(&after[120..136], &b[120..136]);
        s.image = None;
        s.set(0, 15, 1);
        s.save(root).unwrap();
        assert!(!root.join(jog::PATH).exists());
        assert_eq!(dat(root, 0).unwrap()[119], 1);
    }

    #[test]
    fn invalid_crc_blocks_entire_save_and_reserved_bytes_survive() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut s = DeviceSettings::load(root, None).unwrap();
        s.save(root).unwrap();
        let path = root.join("PIONEER/DEVSETTING.DAT");
        let mut b = fs::read(&path).unwrap();
        b[131] = 42;
        fs::write(&path, &b).unwrap();
        s.set(0, 10, 4);
        assert!(s.save(root).is_err());
        assert_eq!(fs::read(&path).unwrap(), b);
        let crc = checksum(0, &b);
        b[136..138].copy_from_slice(&crc);
        fs::write(&path, b).unwrap();
        s.save(root).unwrap();
        assert_eq!(dat(root, 0).unwrap()[131], 42);
    }
}
