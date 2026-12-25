//! Keeping the collection in order: files that moved, duplicate tracks, and backups.

use crate::library::{Library, Track};
use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

// The scheduled backup can run while the foreground restores a collection.
static BACKUP_LOCK: Mutex<()> = Mutex::new(());

impl Library {
    /// Tracks whose audio file is not where the collection says.
    pub fn missing(&self) -> Vec<u32> {
        self.tracks.iter().filter(|t| !t.path.is_file()).map(|t| t.id).collect()
    }

    /// Look for the files of missing tracks under `dirs` (recursively) and point the tracks at
    /// them. A file is taken when it has the track's file name and either its size, or is the
    /// only file of that name found. Only the tracks `among` are looked for, unless it is
    /// empty. Returns the ids of the tracks found.
    pub fn relocate(&mut self, dirs: &[PathBuf], among: &[u32]) -> Vec<u32> {
        let gone = self.missing();
        let missing: HashSet<u32> = gone.iter().copied().filter(|id| among.is_empty() || among.contains(id)).collect();
        if missing.is_empty() {
            return Vec::new();
        }
        let mut files = Vec::new();
        for d in dirs {
            crate::library::collect_audio(d, &mut files);
        }
        let used: HashSet<PathBuf> = self.tracks.iter().filter(|t| !gone.contains(&t.id)).map(|t| t.path.clone()).collect();
        let mut by_name: HashMap<String, Vec<(PathBuf, u64)>> = HashMap::new();
        for f in files {
            let f = f.canonicalize().unwrap_or(f);
            if used.contains(&f) {
                continue;
            }
            let Some(name) = f.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { continue };
            let size = std::fs::metadata(&f).map_or(0, |m| m.len());
            let list = by_name.entry(name).or_default();
            if !list.iter().any(|(p, _)| *p == f) {
                list.push((f, size));
            }
        }
        let mut found = Vec::new();
        let mut taken: HashSet<PathBuf> = HashSet::new();
        for t in self.tracks.iter_mut().filter(|t| missing.contains(&t.id)) {
            let Some(name) = t.path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { continue };
            let Some(cands) = by_name.get(&name) else { continue };
            let free: Vec<&(PathBuf, u64)> = cands.iter().filter(|(p, _)| !taken.contains(p)).collect();
            let same_size: Vec<&&(PathBuf, u64)> = free.iter().filter(|(_, s)| t.file_size > 0 && *s == t.file_size).collect();
            let pick = match (same_size.as_slice(), free.as_slice()) {
                ([one], _) => Some(one.0.clone()),
                ([], [one]) => Some(one.0.clone()),
                _ => None,
            };
            if let Some(p) = pick {
                taken.insert(p.clone());
                t.path = p;
                found.push(t.id);
            }
        }
        found
    }

    /// A track's file was at `old` and is at `new`: where the other missing tracks' files are
    /// if the folder both are in moved as a whole. Only files that are there, and no other
    /// track's.
    pub fn moved_along(&self, old: &Path, new: &Path) -> Vec<(u32, PathBuf)> {
        let (Some(mut from), Some(mut to)) = (old.parent(), new.parent()) else { return Vec::new() };
        // The end the two have in common stayed: what is before it moved.
        while let (Some(a), Some(b)) = (from.file_name(), to.file_name()) {
            if a.to_string_lossy().to_lowercase() != b.to_string_lossy().to_lowercase() {
                break;
            }
            (from, to) = (from.parent().unwrap_or(from), to.parent().unwrap_or(to));
        }
        let mut used: HashSet<PathBuf> = self.tracks.iter().map(|t| t.path.clone()).collect();
        let mut found = Vec::new();
        for t in &self.tracks {
            let Some(p) = t.path.strip_prefix(from).ok().map(|rest| to.join(rest)) else { continue };
            if t.path.is_file() || !p.is_file() {
                continue;
            }
            let p = p.canonicalize().unwrap_or(p);
            if used.insert(p.clone()) {
                found.push((t.id, p));
            }
        }
        found
    }

    /// Point one track at another file (a manual relocate). Fails when another track already
    /// uses that file.
    pub fn set_track_file(&mut self, id: u32, file: &Path) -> Result<()> {
        let file = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
        if self.tracks.iter().any(|t| t.id != id && t.path == file) {
            anyhow::bail!("{} is already in the collection", file.display());
        }
        let t = self.track_mut(id).context("no such track")?;
        t.path = file;
        Ok(())
    }

    /// Put `keep` where the `others` are in playlists; one that has it already just loses them.
    /// The others stay in the collection.
    pub fn stand_in(&mut self, keep: u32, others: &[u32]) {
        for p in self.playlists.iter_mut().filter(|p| p.editable()) {
            if !p.track_ids.contains(&keep) {
                if let Some(first) = p.track_ids.iter_mut().find(|id| others.contains(id)) {
                    *first = keep;
                }
            }
            p.track_ids.retain(|id| !others.contains(id));
        }
    }

    /// Groups of tracks that are probably the same recording: exactly the same artist and
    /// title, as rekordbox groups them; the same ones ignoring case, punctuation and spacing
    /// and length within two seconds; or the same file under another name (see [`same_file`]). Each group is in collection order; groups come in the order of
    /// their first track.
    pub fn duplicates(&self) -> Vec<Vec<u32>> {
        let n = self.tracks.len();
        let mut parent: Vec<usize> = (0..n).collect();
        fn find(p: &mut [usize], mut i: usize) -> usize {
            while p[i] != i {
                p[i] = p[p[i]];
                i = p[i];
            }
            i
        }
        let join = |p: &mut Vec<usize>, a: usize, b: usize| {
            let (ra, rb) = (find(p, a), find(p, b));
            if ra != rb {
                p[ra.max(rb)] = ra.min(rb);
            }
        };
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_size: HashMap<(u64, i64), Vec<usize>> = HashMap::new();
        for (i, t) in self.tracks.iter().enumerate() {
            let title = normalize(&t.title);
            if !title.is_empty() {
                by_name.entry(format!("{}\u{0}{title}", normalize(&t.artist))).or_default().push(i);
            }
            if t.file_size > 0 && t.duration_s > 0.0 {
                by_size.entry((t.file_size, t.duration_s.round() as i64)).or_default().push(i);
            }
        }
        for group in by_name.values() {
            for (k, &a) in group.iter().enumerate() {
                for &b in &group[k + 1..] {
                    let (x, y) = (&self.tracks[a], &self.tracks[b]);
                    if (&x.title, &x.artist) == (&y.title, &y.artist) || same_length(x, y) {
                        join(&mut parent, a, b);
                    }
                }
            }
        }
        for group in by_size.values() {
            for (k, &a) in group.iter().enumerate() {
                for &b in &group[k + 1..] {
                    if find(&mut parent, a) != find(&mut parent, b) && same_file(&self.tracks[a].path, &self.tracks[b].path) {
                        join(&mut parent, a, b);
                    }
                }
            }
        }
        let mut groups: HashMap<usize, Vec<u32>> = HashMap::new();
        for (i, t) in self.tracks.iter().enumerate().take(n) {
            let r = find(&mut parent, i);
            groups.entry(r).or_default().push(t.id);
        }
        let mut out: Vec<(usize, Vec<u32>)> = groups.into_iter().filter(|(_, g)| g.len() > 1).collect();
        out.sort_by_key(|(r, _)| *r);
        out.into_iter().map(|(_, g)| g).collect()
    }

    /// The folder backups are kept in.
    pub fn backup_dir(&self) -> PathBuf {
        self.root().join("backups")
    }

    /// Save, then back up the collection (see [`backup_at`]).
    pub fn backup(&self, keep: usize) -> Result<PathBuf> {
        let _guard = BACKUP_LOCK.lock().map_err(|_| anyhow::anyhow!("backup lock poisoned"))?;
        self.save()?;
        backup_and_rotate(self.root(), keep)
    }

    /// Every folder that can be restored, with its number of tracks (see [`backups_at`]).
    pub fn backups(&self) -> Vec<(PathBuf, usize)> {
        backups_at(self.root())
    }

    /// Put a backup back in place of the current collection, after backing up the current one.
    /// Returns the restored library.
    pub fn restore(&self, backup: &Path, keep: usize) -> Result<Library> {
        use std::{fs, io::ErrorKind};

        let _guard = BACKUP_LOCK.lock().map_err(|_| anyhow::anyhow!("backup lock poisoned"))?;
        let root = self.root();
        let source = backup.canonicalize()?;
        anyhow::ensure!(source != root.canonicalize()?, "cannot restore the live collection");
        anyhow::ensure!(
            source.join("library.json").is_file(),
            "{} is not a rekordcraft backup",
            backup.display()
        );

        let staging = tempfile::Builder::new().prefix(".restore-").tempdir_in(root)?;
        let incoming = staging.path().join("incoming");
        let previous = staging.path().join("previous");
        fs::create_dir(&incoming)?;
        fs::create_dir(&previous)?;
        let library_file = incoming.join("library.json");
        fs::copy(source.join("library.json"), &library_file)?;
        let _: Library = serde_json::from_slice(&fs::read(&library_file)?)
            .context("the backup's library.json is damaged")?;
        for sub in BACKED_UP_DIRS {
            copy_dir(&source.join(sub), &incoming.join(sub))?;
        }

        self.save()?;
        let saved = create_backup_at(root)?;
        let mut moves = Vec::new();
        let install = (|| -> Result<()> {
            for sub in BACKED_UP_DIRS {
                let live = root.join(sub);
                let old = previous.join(sub);
                match fs::rename(&live, &old) {
                    Ok(()) => moves.push((live.clone(), old)),
                    Err(err) if err.kind() == ErrorKind::NotFound => {}
                    Err(err) => return Err(err.into()),
                }
                let new = incoming.join(sub);
                fs::rename(&new, &live)?;
                moves.push((new, live));
            }
            // Publish the collection only after all assets are in place.
            fs::rename(&library_file, root.join("library.json"))?;
            Ok(())
        })();
        if let Err(err) = install {
            let mut rollback_error = None;
            for (from, to) in moves.into_iter().rev() {
                if let Err(err) = fs::rename(to, from) {
                    rollback_error = Some(err);
                }
            }
            if let Some(rollback_error) = rollback_error {
                let recovery = staging.keep();
                return Err(err.context(format!(
                    "restore rollback failed ({rollback_error}); recovery files are in {}",
                    recovery.display()
                )));
            }
            return Err(err);
        }

        let restored = Library::open(root)?;
        rotate_backups(root, keep.saturating_add(1), &[source, saved]);
        Ok(restored)
    }
}

/// Copy the collection stored at `root` (library.json, analyses with grid edits, artwork)
/// into a new folder under `root/backups` named after the time, and keep the newest `keep`
/// of the folders named so; other folders there are left alone. On APFS the copies are clones
/// and take no space until the files change.
pub fn backup_at(root: &Path, keep: usize) -> Result<PathBuf> {
    let _guard = BACKUP_LOCK.lock().map_err(|_| anyhow::anyhow!("backup lock poisoned"))?;
    backup_and_rotate(root, keep)
}

fn backup_and_rotate(root: &Path, keep: usize) -> Result<PathBuf> {
    let dest = create_backup_at(root)?;
    rotate_backups(root, keep, &[]);
    Ok(dest)
}

fn create_backup_at(root: &Path) -> Result<PathBuf> {
    let dir = root.join("backups");
    let mut stamp = chrono::Local::now().format(STAMP).to_string();
    if dir.join(&stamp).exists() {
        stamp = chrono::Local::now().format(STAMP_MS).to_string();
    }
    let dest = dir.join(&stamp);
    let tmp = dir.join(format!(".{stamp}"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    std::fs::copy(root.join("library.json"), tmp.join("library.json")).context("copy library.json")?;
    for sub in BACKED_UP_DIRS {
        copy_dir(&root.join(sub), &tmp.join(sub))?;
    }
    std::fs::rename(&tmp, &dest)?;
    Ok(dest)
}

fn rotate_backups(root: &Path, keep: usize, protected: &[PathBuf]) {
    let backups: Vec<PathBuf> = backup_folders(root).into_iter().filter(|p| is_own_backup(p)).collect();
    let mut excess = backups.len().saturating_sub(keep.max(1));
    for path in backups {
        if excess == 0 {
            break;
        }
        if protected.contains(&path)
            || (!protected.is_empty()
                && path.canonicalize().is_ok_and(|path| protected.contains(&path)))
        {
            continue;
        }
        let _ = std::fs::remove_dir_all(path);
        excess -= 1;
    }
}

/// Names of the folders the app backs up to; the second when the first is taken.
const STAMP: &str = "%Y-%m-%d %H-%M-%S";
const STAMP_MS: &str = "%Y-%m-%d %H-%M-%S%.3f";

/// Whether the app named this folder, so that rotation may delete it. Parsing alone also takes
/// names like "2026-1-2 3-4-5", so the time must format back to the same name.
fn is_own_backup(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return false };
    [STAMP, STAMP_MS]
        .iter()
        .any(|f| chrono::NaiveDateTime::parse_from_str(name, f).is_ok_and(|t| t.format(f).to_string() == name))
}

/// Folders under `root/backups` that hold a collection: those the app did not name first, by
/// name, then the app's own backups, oldest first.
fn backup_folders(root: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(root.join("backups")) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir() && p.join("library.json").is_file() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))
        .collect();
    v.sort_by_cached_key(|p| (is_own_backup(p), p.clone()));
    v
}

/// Every folder under `root/backups` that can be restored, with the number of tracks in each:
/// folders the app did not name first, by name, then the app's own backups, oldest first.
pub fn backups_at(root: &Path) -> Vec<(PathBuf, usize)> {
    backup_folders(root)
        .into_iter()
        .map(|p| {
            let n = std::fs::read(p.join("library.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<Library>(&b).ok())
                .map_or(0, |l| l.tracks.len());
            (p, n)
        })
        .collect()
}

/// When the app last backed up the collection at `root`; folders it did not name do not count.
pub fn last_backup(root: &Path) -> Option<std::time::SystemTime> {
    let newest = backup_folders(root).pop().filter(|p| is_own_backup(p))?;
    std::fs::metadata(newest).ok()?.modified().ok()
}

/// Folders of the library root that a backup holds.
const BACKED_UP_DIRS: [&str; 2] = ["analysis", "artwork"];

/// Copy a folder's files (one level, as the library keeps them). `std::fs::copy` clones on
/// APFS.
fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    let rd = match std::fs::read_dir(from) {
        Ok(rd) => rd,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            match std::fs::symlink_metadata(from) {
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                _ => return Err(err).with_context(|| format!("read {}", from.display())),
            }
        }
        Err(err) => return Err(err).with_context(|| format!("read {}", from.display())),
    };
    for entry in rd {
        let e = entry.with_context(|| format!("read {}", from.display()))?;
        let p = e.path();
        if p.metadata().with_context(|| format!("stat {}", p.display()))?.is_file() {
            std::fs::copy(&p, to.join(e.file_name())).with_context(|| format!("copy {}", p.display()))?;
        }
    }
    Ok(())
}

/// Lower case, letters and digits only, single spaces; "feat." parts and bracketed "original
/// mix" are kept, since remixes and edits are different tracks.
fn normalize(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with(' ') && !out.is_empty() {
            out.push(' ');
        }
    }
    out.trim_end().to_string()
}

/// Whether two files of one size hold the same: blocks from four places in them are compared.
/// The size alone says little, uncompressed files of one length all have the same.
fn same_file(a: &Path, b: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let blocks = |p: &Path| -> std::io::Result<Vec<u8>> {
        let mut f = std::fs::File::open(p)?;
        let len = f.metadata()?.len();
        let mut out = Vec::new();
        for k in 1..=4 {
            f.seek(SeekFrom::Start(len * k / 5))?;
            (&mut f).take(16 * 1024).read_to_end(&mut out)?;
        }
        Ok(out)
    };
    matches!((blocks(a), blocks(b)), (Ok(a), Ok(b)) if a == b)
}

fn same_length(a: &Track, b: &Track) -> bool {
    a.duration_s <= 0.0 || b.duration_s <= 0.0 || (a.duration_s - b.duration_s).abs() <= 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u32, artist: &str, title: &str, secs: f32, size: u64, path: &str) -> Track {
        Track { id, artist: artist.into(), title: title.into(), duration_s: secs, file_size: size, path: path.into(), ..Default::default() }
    }

    #[test]
    fn finds_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, byte: u8| {
            let p = dir.path().join(name);
            std::fs::write(&p, [byte; 555]).unwrap();
            p.to_string_lossy().into_owned()
        };
        let mut lib = Library::default();
        lib.tracks = vec![
            track(1, "Daft Punk", "One More Time", 320.0, 100, "/a/1.mp3"),
            track(2, "daft punk", "One more time!", 321.5, 200, "/b/1.mp3"),
            track(3, "Daft Punk", "One More Time (Remix)", 320.0, 300, "/c/1.mp3"),
            track(4, "Daft Punk", "One More Time", 250.0, 400, "/d/1.mp3"),
            track(5, "X", "Y", 200.0, 555, &file("5.wav", 1)),
            track(6, "", "1", 200.4, 555, &file("6.wav", 1)),
            track(7, "", "Other sound", 200.0, 555, &file("7.wav", 2)),
            track(8, "", "Gone", 200.0, 555, "/g/1.wav"),
        ];
        assert_eq!(lib.duplicates(), vec![vec![1, 2, 4], vec![5, 6]]);
    }

    #[test]
    fn one_track_stands_in_for_its_duplicates_in_playlists() {
        let mut lib = Library::default();
        let lists = [vec![1, 2, 3], vec![9, 3, 8, 2], vec![2, 1], vec![8]];
        let ids: Vec<u32> = lists.iter().map(|_| lib.create_playlist("p")).collect();
        for (id, l) in ids.iter().zip(lists) {
            lib.playlist_mut(*id).unwrap().track_ids = l;
        }
        lib.stand_in(1, &[2, 3]);
        let after: Vec<Vec<u32>> = ids.iter().map(|id| lib.playlist_mut(*id).unwrap().track_ids.clone()).collect();
        assert_eq!(after, [vec![1], vec![9, 1, 8], vec![1], vec![8]]);
    }

    #[test]
    fn relocates_by_name_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let new = dir.path().join("moved");
        std::fs::create_dir_all(new.join("deep")).unwrap();
        std::fs::write(new.join("deep/song.mp3"), vec![0u8; 10]).unwrap();
        std::fs::write(new.join("other.mp3"), vec![0u8; 7]).unwrap();
        // Two files named alike: the one with the track's size wins.
        std::fs::write(new.join("twin.mp3"), vec![0u8; 3]).unwrap();
        std::fs::create_dir_all(new.join("x")).unwrap();
        std::fs::write(new.join("x/twin.mp3"), vec![0u8; 4]).unwrap();
        let mut lib = Library::default();
        lib.tracks = vec![
            track(1, "", "", 0.0, 10, "/gone/song.mp3"),
            track(2, "", "", 0.0, 4, "/gone/twin.mp3"),
            track(3, "", "", 0.0, 1, "/gone/nowhere.mp3"),
        ];
        assert_eq!(lib.missing(), vec![1, 2, 3]);
        let found = lib.relocate(std::slice::from_ref(&new), &[2]);
        assert_eq!(found, vec![2], "only the one asked for");
        let found = lib.relocate(std::slice::from_ref(&new), &[]);
        assert_eq!(found, vec![1]);
        assert!(lib.track(1).unwrap().path.ends_with("deep/song.mp3"));
        assert!(lib.track(2).unwrap().path.ends_with("x/twin.mp3"));
        assert_eq!(lib.missing(), vec![3]);
    }

    #[test]
    fn a_folder_that_moved_is_followed() {
        let dir = tempfile::tempdir().unwrap();
        let new = dir.path().canonicalize().unwrap().join("New/Music");
        std::fs::create_dir_all(new.join("House")).unwrap();
        for f in ["House/1.mp3", "House/2.mp3", "3.mp3", "4.mp3"] {
            std::fs::write(new.join(f), b"x").unwrap();
        }
        let mut lib = Library::default();
        lib.tracks = vec![
            track(1, "", "", 0.0, 1, "/Old/Music/House/1.mp3"),
            track(2, "", "", 0.0, 1, "/Old/music/House/2.mp3"),
            track(3, "", "", 0.0, 1, "/Old/Music/3.mp3"),
            track(4, "", "", 0.0, 1, "/Other/4.mp3"),
            track(5, "", "", 0.0, 1, "/Old/Music/gone.mp3"),
            // Its file is there already.
            track(6, "", "", 0.0, 1, &new.join("3.mp3").to_string_lossy()),
        ];
        lib.set_track_file(1, &new.join("House/1.mp3")).unwrap();
        let old = Path::new("/Old/Music/House/1.mp3");
        let found = lib.moved_along(old, &new.join("House/1.mp3"));
        // "Old" became "New": "music" is as good as "Music" only on a disk that takes both.
        let found: Vec<u32> = found.into_iter().map(|(id, _)| id).collect();
        assert!(found == [2] || found.is_empty(), "{found:?}");
        // Moved and renamed at once.
        lib.tracks.pop();
        assert_eq!(lib.moved_along(old, &new.join("House/1.mp3")).last(), Some(&(3, new.join("3.mp3"))));
    }

    #[test]
    fn restore_keeps_live_files_when_backup_assets_are_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path()).unwrap();
        lib.save().unwrap();
        std::fs::write(dir.path().join("analysis/live.json"), b"live grid").unwrap();
        std::fs::create_dir(dir.path().join("artwork")).unwrap();
        std::fs::write(dir.path().join("artwork/live.png"), b"live artwork").unwrap();
        std::fs::copy(dir.path().join("library.json"), source.path().join("library.json")).unwrap();
        std::fs::write(source.path().join("artwork"), b"not a directory").unwrap();

        let result = lib.restore(source.path(), 3);
        assert_eq!(std::fs::read(dir.path().join("analysis/live.json")).unwrap(), b"live grid");
        assert_eq!(std::fs::read(dir.path().join("artwork/live.png")).unwrap(), b"live artwork");
        assert!(result.is_err());
    }

    #[test]
    fn restore_rejects_the_live_root() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path()).unwrap();
        lib.save().unwrap();
        std::fs::write(dir.path().join("analysis/live.json"), b"live grid").unwrap();

        assert!(lib.restore(&dir.path().join("analysis/.."), 3).is_err());
        assert!(dir.path().join("analysis/live.json").is_file());
    }

    #[test]
    fn restore_preserves_the_selected_old_backup_when_rotating() {
        let dir = tempfile::tempdir().unwrap();
        let mut lib = Library::open(dir.path()).unwrap();
        lib.tracks.push(track(1, "A", "B", 1.0, 1, "/x.mp3"));
        let selected = lib.backup(3).unwrap();
        let oldest = selected.with_file_name("2000-01-01 00-00-00");
        std::fs::rename(selected, &oldest).unwrap();
        lib.tracks.clear();
        let newer = oldest.with_file_name("2000-01-02 00-00-00");
        std::fs::rename(lib.backup(3).unwrap(), newer).unwrap();

        let restored = lib.restore(&oldest, 1).unwrap();
        assert_eq!(restored.tracks.len(), 1);
        assert_eq!(restored.backups().iter().map(|(_, n)| *n).collect::<Vec<_>>(), vec![1, 0]);
        assert!(oldest.join("library.json").is_file());
    }

    #[test]
    fn backup_and_restore() {
        let dir = tempfile::tempdir().unwrap();
        let mut lib = Library::open(dir.path()).unwrap();
        lib.tracks.push(track(1, "A", "B", 1.0, 1, "/x.mp3"));
        std::fs::write(dir.path().join("analysis/1.json"), b"{}").unwrap();
        let b = lib.backup(3).unwrap();
        assert!(b.join("analysis/1.json").is_file());
        lib.tracks.clear();
        let _ = std::fs::remove_file(dir.path().join("analysis/1.json"));
        lib.save().unwrap();
        let back = lib.restore(&b, 3).unwrap();
        assert_eq!(back.tracks.len(), 1);
        assert!(dir.path().join("analysis/1.json").is_file());
        // The state before the restore was backed up too.
        assert_eq!(back.backups().iter().map(|(_, n)| *n).collect::<Vec<_>>(), vec![1, 0]);
        for _ in 0..4 {
            std::thread::sleep(std::time::Duration::from_millis(2));
            back.backup(3).unwrap();
        }
        assert_eq!(back.backups().len(), 3);
    }

    /// A folder under `root/backups` holding an empty collection.
    fn put_backup(root: &Path, name: &str) -> PathBuf {
        let dir = root.join("backups").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("library.json"), serde_json::to_vec(&Library::default()).unwrap()).unwrap();
        dir
    }

    #[test]
    fn rotation_leaves_folders_the_app_did_not_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        Library::open(root).unwrap().save().unwrap();
        let mut others: Vec<PathBuf> = (0..10).map(|n| put_backup(root, &format!("before-x-{n}"))).collect();
        // Names that only resemble the app's.
        others.push(put_backup(root, "2000-01-01 00-00-00 copy"));
        others.push(put_backup(root, "2000-1-1 0-0-0"));

        let new = backup_at(root, 10).unwrap();
        assert!(new.is_dir(), "the new backup was deleted");
        assert!(others.iter().all(|p| p.is_dir()), "a folder the app did not make was deleted");

        // The app's own backups are still limited, with and without milliseconds in the name.
        let old = [put_backup(root, "2000-01-01 00-00-00"), put_backup(root, "2000-01-01 00-00-00.123")];
        let newest = backup_at(root, 2).unwrap();
        assert!(old.iter().all(|p| !p.exists()));
        assert!(others.iter().all(|p| p.is_dir()));
        // Every folder is still listed, the app's own last.
        let listed: Vec<PathBuf> = backups_at(root).into_iter().map(|(p, _)| p).collect();
        assert_eq!(listed.len(), others.len() + 2);
        assert_eq!(listed[others.len()..], [new, newest]);
    }

    #[test]
    fn last_backup_ignores_folders_the_app_did_not_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        put_backup(root, "before-x");
        assert!(last_backup(root).is_none());
        put_backup(root, "2000-01-01 00-00-00");
        assert!(last_backup(root).is_some());
    }
}
