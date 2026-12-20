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
    [9, 10, 12, 13, 15]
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
    pub fn apply_defaults(&mut self, p: &PlayerSettings) {
        self.set(0, 10, [1, 3, 4][p.waveform_color.min(2) as usize]);
        self.set(0, 12, 1 + u8::from(p.key_alphanumeric));
        self.set(0, 13, 1 + u8::from(p.waveform_left));
        self.set(3, 4, 0x80 + u8::from(p.divisions_phrase));
    }
    pub fn load(root: &Path, defaults: Option<&PlayerSettings>) -> Result<Self> {
        ensure!(root.is_dir(), "Device unavailable");
        let saved = DeviceManifest::read(root)?.and_then(|m| m.settings);
        let new_drive = saved.is_none();
        let mut s = saved.unwrap_or_default();
        if new_drive {
            if let Some(p) = defaults {
                s.apply_defaults(p)
            }
        }
        for (i, (name, _)) in SETTINGS_FILES.iter().enumerate() {
            let bytes = dat(root, i)?;
            let exists = root.join("PIONEER").join(name).try_exists()?;
            for at in offsets(i) {
                let key = i * 256 + at;
                if exists || !s.values.contains_key(&key) {
                    s.values.insert(key, bytes[104 + at]);
                }
            }
        }
        if root.join(PDB).try_exists()? {
            s.menu = Menu::read(&fs::read(root.join(PDB))?)?;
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

    fn changes(&self, root: &Path) -> Result<Vec<Change>> {
        let mut changes = vec![];
        for (i, (name, _)) in SETTINGS_FILES.iter().enumerate() {
            let path = root.join("PIONEER").join(name);
            let mut b = dat(root, i)?;
            let mut changed = !path.try_exists()?;
            for at in offsets(i) {
                if let Some(&v) = self.values.get(&(i * 256 + at)) {
                    if valid(i, at, v) && v != b[104 + at] {
                        b[104 + at] = v;
                        changed = true;
                    }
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
        publish(root, self.changes(root)?)
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        ensure!(root.is_dir(), "Device unavailable");
        let mut changes = self.changes(root)?;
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
