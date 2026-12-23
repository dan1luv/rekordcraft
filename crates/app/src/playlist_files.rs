//! Playlists as files: rekordbox's "Export a playlist to a file" (.txt, .m3u8), Import Playlist
//! (.m3u, .m3u8, .pls), and a playlist made of an Explorer folder.

use std::path::{Path, PathBuf};

use rekordcraft_core::library::Track;

use crate::browser::Col;
use crate::App;

/// The extensions Import Playlist takes.
pub const IMPORTED: [&str; 3] = ["m3u", "m3u8", "pls"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// The track list as a table, for reading and spreadsheets.
    Txt,
    /// The files, for music apps.
    M3u8,
}

impl App {
    /// File/Playlist ▸ Import Playlist: a playlist file becomes a playlist of its tracks,
    /// importing the files not in the collection yet.
    pub(crate) fn import_playlist_file(&mut self, file: &Path) {
        let Ok(bytes) = std::fs::read(file) else {
            self.status = format!("Can't read {}", file.display());
            return;
        };
        let text = String::from_utf8_lossy(&bytes);
        let dir = file.parent().unwrap_or(Path::new("/"));
        let pls = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("pls"));
        let paths = existing(if pls { pls_entries(&text) } else { m3u_entries(&text) }, dir);
        let new: Vec<PathBuf> = paths.iter().filter(|p| self.lib.track_by_path(p).is_none()).cloned().collect();
        let added = self.lib.import_paths(&new);
        let ids: Vec<u32> = paths.iter().filter_map(|p| self.lib.track_by_path(p)).collect();
        let name = file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Imported".into());
        self.status = format!("Imported playlist \"{name}\": {} tracks ({} new)", ids.len(), added.len());
        self.playlist_of(&name, ids);
        if self.prefs.settings.auto_analyze && !added.is_empty() {
            self.analyze(added);
        }
    }

    /// Playlist ▸ Export a playlist to a file: asks where to, and saves it.
    pub(crate) fn export_playlist_file(&mut self, pid: u32, format: Format) {
        let Some(p) = self.lib.playlists.iter().find(|p| p.id == pid && !p.is_folder) else { return };
        let ext = match format {
            Format::Txt => "txt",
            Format::M3u8 => "m3u8",
        };
        let Some(f) = rfd::FileDialog::new().add_filter(ext, &[ext]).set_file_name(format!("{}.{ext}", p.name)).save_file() else { return };
        self.status = match std::fs::write(&f, self.playlist_file(pid, format)) {
            Ok(()) => format!("Saved {}", f.display()),
            Err(e) => format!("Save failed: {e}"),
        };
    }

    fn playlist_file(&self, pid: u32, format: Format) -> Vec<u8> {
        let ids = self.lib.playlists.iter().find(|p| p.id == pid).map(|p| p.track_ids.as_slice()).unwrap_or_default();
        let tracks: Vec<&Track> = ids.iter().filter_map(|id| self.lib.track(*id)).collect();
        match format {
            Format::Txt => utf16(&self.table(&tracks)),
            Format::M3u8 => {
                let mut out = String::from("#EXTM3U\r\n");
                for t in tracks {
                    out.push_str(&format!("#EXTINF:{},{} - {}\r\n{}\r\n", t.duration_s as u32, t.artist, t.display_title(), t.path.display()));
                }
                out.into_bytes()
            }
        }
    }

    /// The list's columns, the track's place first, separated by tabs; written as rekordbox
    /// writes its own (compared with a file of rekordbox 7 in Russian). It has no Preview column,
    /// and an artwork's cell is empty.
    fn table(&self, tracks: &[&Track]) -> String {
        let cols: Vec<Col> = std::iter::once(Col::Index).chain(self.prefs.columns.iter().copied().filter(|c| !matches!(c, Col::Index | Col::Preview))).collect();
        let row = |cells: Vec<String>| cells.iter().map(|c| c.replace(['\t', '\r', '\n'], " ")).collect::<Vec<_>>().join("\t") + "\n";
        let mut out = row(cols.iter().map(|c| header(*c).to_owned()).collect());
        for (i, t) in tracks.iter().enumerate() {
            out += &row(cols
                .iter()
                .map(|c| match c {
                    Col::Index => (i + 1).to_string(),
                    Col::Rating => format!("{:<5}", "*".repeat(usize::from(t.rating.min(5)))),
                    Col::Bpm if t.bpm <= 0.0 => String::new(),
                    Col::DateAdded => t.date_added.clone(),
                    // The k is a Latin one there too.
                    Col::Bitrate if t.bitrate > 0 => format!("{} kбит/с", t.bitrate),
                    c => c.text(t, self),
                })
                .collect());
        }
        out
    }

    /// A playlist of the collection's tracks in a folder on disk, or, when the folder itself
    /// has none, of those in the folders under it.
    pub(crate) fn folder_to_playlist(&mut self, dir: &Path) {
        let ids = |inside: &dyn Fn(&Path) -> bool| {
            let mut v: Vec<&Track> = self.lib.tracks.iter().filter(|t| inside(&t.path)).collect();
            v.sort_by_key(|t| t.path.to_string_lossy().to_lowercase());
            v.iter().map(|t| t.id).collect::<Vec<u32>>()
        };
        let mut tracks = ids(&|p| p.parent() == Some(dir));
        if tracks.is_empty() {
            tracks = ids(&|p| p.starts_with(dir));
        }
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dir.display().to_string());
        self.status = format!("Created playlist \"{name}\": {} tracks", tracks.len());
        self.playlist_of(&name, tracks);
    }

    fn playlist_of(&mut self, name: &str, ids: Vec<u32>) {
        let pid = self.lib.new_node(name, 0, false);
        if let Some(p) = self.lib.playlist_mut(pid) {
            p.track_ids = ids;
        }
        self.save();
    }
}

/// A column's name in the text file: in full, where the list shortens it.
fn header(c: Col) -> &'static str {
    match c {
        Col::Artwork => "Обложка",
        Col::Color => "Цвет",
        Col::Comment => "Комментарии",
        Col::MyTag => "Свой тег",
        c => c.menu_name(),
    }
}

/// UTF-16 with a byte order mark, which rekordbox's text files are in.
fn utf16(text: &str) -> Vec<u8> {
    std::iter::once(0xfeff).chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect()
}

fn m3u_entries(text: &str) -> Vec<String> {
    text.lines().map(|l| l.trim().trim_start_matches('\u{feff}')).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_owned).collect()
}

/// `FileN=` lines of a .pls in the order of their numbers.
fn pls_entries(text: &str) -> Vec<String> {
    let mut v: Vec<(u32, String)> = text
        .lines()
        .filter_map(|l| {
            let (key, value) = l.trim().trim_start_matches('\u{feff}').split_once('=')?;
            let n = key.trim().to_ascii_lowercase().strip_prefix("file")?.parse().ok()?;
            Some((n, value.trim().to_owned()))
        })
        .collect();
    v.sort_by_key(|e| e.0);
    v.into_iter().map(|e| e.1).collect()
}

/// The files entries stand for, those that exist; relative ones are beside the playlist.
fn existing(entries: Vec<String>, dir: &Path) -> Vec<PathBuf> {
    entries
        .iter()
        .filter_map(|e| {
            let plain = |s: &str| Some(dir.join(s)).filter(|p| p.is_file());
            let Some(url) = e.strip_prefix("file://") else { return plain(e) };
            let url = url.strip_prefix("localhost").unwrap_or(url);
            // Windows: file:///C:/…
            let url = if cfg!(windows) { url.trim_start_matches('/') } else { url };
            plain(url).or_else(|| plain(&unescape(url)))
        })
        .map(|p| p.canonicalize().unwrap_or(p))
        .collect()
}

/// `%20` and the like in a file URL.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |k: usize| b.get(k).and_then(|c| char::from(*c).to_digit(16)).map(|d| d as u8);
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push(h * 16 + l);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(dir: &Path) -> App {
        let mut app = App::test_app();
        app.lib = rekordcraft_core::library::Library::open(dir).unwrap();
        app
    }

    #[test]
    fn m3u_paths_resolve_parent_components_in_playlist_order() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let manifest = dir.join("../Cargo.toml").canonicalize().unwrap();
        let main = dir.join("main.rs").canonicalize().unwrap();
        let paths = existing(m3u_entries("#EXTM3U\n../Cargo.toml\nmain.rs\n../Cargo.toml\n"), &dir);
        assert_eq!(paths, [manifest.clone(), main, manifest]);
    }

    #[test]
    fn pls_files_are_read_by_number_with_urls() {
        let dir = tempfile::tempdir().unwrap();
        for n in ["one.mp3", "two é.mp3", "100%.mp3"] {
            std::fs::write(dir.path().join(n), b"").unwrap();
        }
        let root = dir.path().canonicalize().unwrap();
        let slash = if cfg!(windows) { "/" } else { "" };
        let url = root.to_string_lossy().replace('\\', "/");
        let text = format!(
            "[playlist]\r\nFile2=file://{slash}{url}/two%20%C3%A9.mp3\r\nTitle2=Two\r\nfile1=one.mp3\r\nFile10=gone.mp3\r\nFile3=file://{slash}{url}/100%.mp3\r\nNumberOfEntries=4\r\nVersion=2\r\n"
        );
        let names: Vec<String> = existing(pls_entries(&text), &root).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["one.mp3", "two é.mp3", "100%.mp3"]);
    }

    #[test]
    fn text_file_is_the_list_with_places() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.prefs.columns = vec![Col::Preview, Col::Artwork, Col::Title, Col::Index, Col::Comment, Col::Bpm, Col::Rating, Col::Time, Col::DateAdded, Col::Bitrate];
        let a = app.lib.add_track(Track { path: "/m/a.mp3".into(), title: "One\ttab".into(), bpm: 126.0, rating: 3, duration_s: 331.9, artist: "Someone".into(), date_added: "2026-09-04".into(), bitrate: 320, ..Default::default() });
        let b = app.lib.add_track(Track { path: "/m/b.mp3".into(), title: "Два".into(), ..Default::default() });
        let pid = app.lib.create_playlist("List");
        app.lib.playlist_mut(pid).unwrap().track_ids = vec![b, a];
        let bytes = app.playlist_file(pid, Format::Txt);
        assert_eq!(bytes[..2], [0xff, 0xfe]);
        let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        let text = String::from_utf16(&units).unwrap();
        let lines: Vec<&str> = text.split('\n').collect();
        assert_eq!(lines[0], "#\tОбложка\tНазвание дорожки\tКомментарии\tBPM\tРейтинг\tРазмер\tДата добавления\tБитрейт");
        assert_eq!(lines[1], "1\t\tДва\t\t\t     \t00:00\t\t");
        assert_eq!(lines[2], "2\t\tOne tab\t\t126,00\t***  \t05:31\t2026-09-04\t320 kбит/с");
        assert_eq!(lines[3..], [""]);

        let m3u8 = String::from_utf8(app.playlist_file(pid, Format::M3u8)).unwrap();
        assert_eq!(m3u8, "#EXTM3U\r\n#EXTINF:0, - Два\r\n/m/b.mp3\r\n#EXTINF:331,Someone - One\ttab\r\n/m/a.mp3\r\n");
    }

    #[test]
    fn a_folder_becomes_a_playlist_of_its_tracks() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let mut add = |p: &str| app.lib.add_track(Track { path: p.into(), ..Default::default() });
        let (b, a, deep) = (add("/m/set/b.mp3"), add("/m/set/a.mp3"), add("/m/set/old/c.mp3"));
        app.lib.create_playlist("Older");
        app.folder_to_playlist(Path::new("/m/set"));
        let first = app.lib.children(0)[0].clone();
        assert_eq!((first.name.as_str(), first.track_ids), ("set", vec![a, b]), "on top, by file name");
        app.folder_to_playlist(Path::new("/m"));
        assert_eq!(app.lib.children(0)[0].track_ids, [a, b, deep], "nothing in the folder itself: all under it");
    }
}
