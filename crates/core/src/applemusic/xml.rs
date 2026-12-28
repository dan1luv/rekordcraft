//! The library XML of iTunes, or of Music's File › Library › Export Library…: an Apple property
//! list with a dictionary of tracks and an array of playlists. It is only read.

use super::{build_lists, AmKind, AmLibrary, AmTrack, RawPlaylist};
use crate::library::Track;
use crate::rbxml::location_path;
use anyhow::{bail, Context, Result};
use quick_xml::events::Event;
use std::collections::HashMap;
use std::path::Path;

/// What the ids of an XML's tracks and playlists start with, so that they are never taken for
/// Music's own.
pub const PREFIX: &str = "xml:";

pub fn is_xml(pid: &str) -> bool {
    pid.starts_with(PREFIX)
}

type Dict = HashMap<String, Value>;

#[derive(Debug)]
enum Value {
    Text(String),
    Bool(bool),
    Array(Vec<Value>),
    Dict(Dict),
}

/// A dictionary or array that is not closed yet, and the key its next value has.
enum Open {
    Array(Vec<Value>),
    Dict(Dict, Option<String>),
}

pub fn read(path: &Path) -> Result<AmLibrary> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    parse(&bytes)
}

pub fn parse(bytes: &[u8]) -> Result<AmLibrary> {
    let Value::Dict(mut root) = plist(bytes)? else { bail!("this is not an iTunes library") };
    let Some(Value::Dict(tracks)) = root.remove("Tracks") else { bail!("this is not an iTunes library: it has no tracks") };
    let playlists = match root.remove("Playlists") {
        Some(Value::Array(p)) => p,
        _ => Vec::new(),
    };
    Ok(library(tracks, playlists))
}

fn plist(bytes: &[u8]) -> Result<Value> {
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let mut buf = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    // The text of the element being read, joined around its entities.
    let mut text = String::new();
    loop {
        let done = match reader.read_event_into(&mut buf).context("the XML is malformed")? {
            Event::Start(e) => {
                text.clear();
                match e.name().0 {
                    "dict" => open.push(Open::Dict(Dict::new(), None)),
                    "array" => open.push(Open::Array(Vec::new())),
                    _ => {}
                }
                None
            }
            Event::Empty(e) => match e.name().0 {
                "true" => Some(Value::Bool(true)),
                "false" => Some(Value::Bool(false)),
                "dict" => Some(Value::Dict(Dict::new())),
                "array" => Some(Value::Array(Vec::new())),
                "string" | "data" => Some(Value::Text(String::new())),
                _ => None,
            },
            Event::Text(t) => {
                text.push_str(&t);
                None
            }
            Event::CData(t) => {
                text.push_str(&t);
                None
            }
            Event::GeneralRef(r) => {
                match quick_xml::escape::unescape(&format!("&{};", &*r)) {
                    Ok(c) => text.push_str(&c),
                    Err(_) => bail!("the XML is malformed: unknown entity {}", &*r),
                }
                None
            }
            Event::End(e) => match e.name().0 {
                "key" => {
                    if let Some(Open::Dict(_, key)) = open.last_mut() {
                        *key = Some(std::mem::take(&mut text));
                    }
                    None
                }
                "dict" | "array" => open.pop().map(|o| match o {
                    Open::Array(a) => Value::Array(a),
                    Open::Dict(d, _) => Value::Dict(d),
                }),
                "string" | "integer" | "real" | "date" => Some(Value::Text(std::mem::take(&mut text))),
                "true" => Some(Value::Bool(true)),
                "false" => Some(Value::Bool(false)),
                // A smart playlist's rules; not needed, but the key must be there.
                "data" => Some(Value::Text(String::new())),
                _ => None,
            },
            Event::Eof => bail!("this is not an iTunes library, or it is not complete"),
            _ => None,
        };
        buf.clear();
        let Some(v) = done else { continue };
        match open.last_mut() {
            None => return Ok(v),
            Some(Open::Array(a)) => a.push(v),
            Some(Open::Dict(d, key)) => {
                if let Some(k) = key.take() {
                    d.insert(k, v);
                }
            }
        }
    }
}

fn text(d: &Dict, key: &str) -> String {
    match d.get(key) {
        Some(Value::Text(s)) => s.trim().to_string(),
        _ => String::new(),
    }
}

fn number<T: std::str::FromStr + Default>(d: &Dict, key: &str) -> T {
    text(d, key).parse().unwrap_or_default()
}

fn yes(d: &Dict, key: &str) -> bool {
    matches!(d.get(key), Some(Value::Bool(true)))
}

/// The persistent ID, or for the oldest files the number the file itself uses.
fn id(d: &Dict, persistent: &str, number: &str) -> String {
    let p = text(d, persistent);
    format!("{PREFIX}{}", if p.is_empty() { text(d, number) } else { p })
}

fn library(tracks: Dict, playlists: Vec<Value>) -> AmLibrary {
    let mut lib = AmLibrary::default();
    // Playlists name tracks by Track ID.
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut order: Vec<(u64, String)> = Vec::new();
    for (key, t) in &tracks {
        let Value::Dict(t) = t else { continue };
        let location = text(t, "Location");
        if !location.starts_with("file:") || ["Protected", "Has Video", "Movie", "TV Show"].iter().any(|k| yes(t, k)) {
            lib.skipped += 1;
            continue;
        }
        let track = track(t, location_path(&location));
        ids.insert(key.clone(), track.pid.clone());
        order.push((key.parse().unwrap_or(u64::MAX), track.pid.clone()));
        lib.tracks.insert(track.pid.clone(), track);
    }
    let lists = playlists
        .iter()
        .filter_map(|p| if let Value::Dict(p) = p { Some(p) } else { None })
        .map(|p| RawPlaylist {
            pid: id(p, "Playlist Persistent ID", "Playlist ID"),
            parent: Some(text(p, "Parent Persistent ID")).filter(|s| !s.is_empty()).map(|s| format!("{PREFIX}{s}")),
            name: text(p, "Name"),
            kind: if yes(p, "Folder") {
                AmKind::Folder
            } else if p.contains_key("Smart Info") {
                AmKind::Smart
            } else {
                AmKind::Playlist
            },
            distinguished: p.contains_key("Distinguished Kind"),
            master: yes(p, "Master"),
            items: match p.get("Playlist Items") {
                // An unknown one stays unknown, and is counted as left out.
                Some(Value::Array(a)) => a.iter().filter_map(|i| if let Value::Dict(i) = i { Some(text(i, "Track ID")) } else { None }).map(|k| ids.get(&k).cloned().unwrap_or(k)).collect(),
                _ => Vec::new(),
            },
        })
        .collect();
    build_lists(&mut lib, lists);
    // An exported playlist has no list of everything.
    if lib.all.is_empty() {
        order.sort();
        lib.all = order.into_iter().map(|(_, pid)| pid).collect();
    }
    lib
}

fn track(d: &Dict, path: std::path::PathBuf) -> AmTrack {
    let info = Track {
        title: text(d, "Name"),
        artist: text(d, "Artist"),
        album: text(d, "Album"),
        album_artist: text(d, "Album Artist"),
        composer: text(d, "Composer"),
        genre: text(d, "Genre"),
        comment: text(d, "Comments"),
        year: number(d, "Year"),
        track_number: number(d, "Track Number"),
        disc_number: number(d, "Disc Number"),
        bpm: number(d, "BPM"),
        // One it works out from the album is not the user's.
        rating: if yes(d, "Rating Computed") { 0 } else { (number::<u8>(d, "Rating") / 20).min(5) },
        ..Default::default()
    };
    AmTrack {
        pid: id(d, "Persistent ID", "Track ID"),
        available: path.exists(),
        path,
        title: info.title.clone(),
        artist: info.artist.clone(),
        album: info.album.clone(),
        genre: info.genre.clone(),
        grouping: text(d, "Grouping"),
        bpm: info.bpm,
        duration_s: number::<f32>(d, "Total Time") / 1000.0,
        info: Some(Box::new(info)),
    }
}

impl AmTrack {
    /// Put the information of an iTunes library into the collection's track: what iTunes has
    /// replaces what is there, what it lacks stays. An analysed track keeps its BPM.
    pub fn give_info(&self, to: &mut Track, grouping: bool) {
        let Some(i) = &self.info else { return };
        for (from, to) in [
            (&i.title, &mut to.title),
            (&i.artist, &mut to.artist),
            (&i.album, &mut to.album),
            (&i.album_artist, &mut to.album_artist),
            (&i.composer, &mut to.composer),
            (&i.genre, &mut to.genre),
            (&i.comment, &mut to.comment),
        ] {
            if !from.is_empty() {
                to.clone_from(from);
            }
        }
        if i.year > 0 {
            to.year = i.year;
        }
        if i.track_number > 0 {
            to.track_number = i.track_number;
        }
        if i.disc_number > 0 {
            to.disc_number = i.disc_number;
        }
        if i.rating > 0 {
            to.rating = i.rating;
        }
        if i.bpm > 0.0 && !to.analyzed {
            to.bpm = i.bpm;
        }
        if grouping && !self.grouping.is_empty() {
            to.label.clone_from(&self.grouping);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Library;

    /// A library as Music exports it, `song` being a file that is there.
    fn sample(song: &Path) -> String {
        let url = song.display().to_string().replace('&', "&#38;").replace(' ', "%20");
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple Computer//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Major Version</key><integer>1</integer>
	<key>Date</key><date>2026-01-02T03:04:05Z</date>
	<key>Show Content Ratings</key><true/>
	<key>Tracks</key>
	<dict>
		<key>101</key>
		<dict>
			<key>Track ID</key><integer>101</integer>
			<key>Name</key><string>Salt &#38; Neon &lt;Dub&gt;</string>
			<key>Artist</key><string>Mira Hölt</string>
			<key>Album Artist</key><string>Various</string>
			<key>Genre</key><string>House</string>
			<key>Grouping</key><string>Peak</string>
			<key>Total Time</key><integer>215500</integer>
			<key>Year</key><integer>2021</integer>
			<key>BPM</key><integer>124</integer>
			<key>Rating</key><integer>80</integer>
			<key>Persistent ID</key><string>AAAA</string>
			<key>Track Type</key><string>File</string>
			<key>Location</key><string>file://{url}</string>
		</dict>
		<key>99</key>
		<dict>
			<key>Track ID</key><integer>99</integer>
			<key>Name</key><string>Gone</string>
			<key>Rating</key><integer>60</integer><key>Rating Computed</key><true/>
			<key>Persistent ID</key><string>BBBB</string>
			<key>Location</key><string>file://localhost/nowhere/gone%20one.mp3</string>
		</dict>
		<key>103</key>
		<dict><key>Track ID</key><integer>103</integer><key>Name</key><string>Cloud</string><key>Persistent ID</key><string>CCCC</string></dict>
		<key>104</key>
		<dict><key>Track ID</key><integer>104</integer><key>Has Video</key><true/><key>Persistent ID</key><string>DDDD</string><key>Location</key><string>file:///x/film.mp4</string></dict>
	</dict>
	<key>Playlists</key>
	<array>
		<dict><key>Name</key><string>Library</string><key>Master</key><true/><key>Playlist Persistent ID</key><string>M</string>
			<key>Playlist Items</key><array><dict><key>Track ID</key><integer>101</integer></dict><dict><key>Track ID</key><integer>99</integer></dict><dict><key>Track ID</key><integer>103</integer></dict></array></dict>
		<dict><key>Name</key><string>Music</string><key>Distinguished Kind</key><integer>4</integer><key>Playlist Persistent ID</key><string>D</string></dict>
		<dict><key>Name</key><string>Sets</string><key>Folder</key><true/><key>Playlist Persistent ID</key><string>F</string></dict>
		<dict><key>Name</key><string>Friday</string><key>Playlist Persistent ID</key><string>P</string><key>Parent Persistent ID</key><string>F</string>
			<key>Playlist Items</key><array><dict><key>Track ID</key><integer>99</integer></dict><dict><key>Track ID</key><integer>103</integer></dict><dict><key>Track ID</key><integer>101</integer></dict></array></dict>
		<dict><key>Name</key><string>Loved</string><key>Smart Info</key><data>
			AQEAAwAAAAI=
			</data><key>Playlist Persistent ID</key><string>S</string><key>Playlist Items</key><array/></dict>
	</array>
	<key>Music Folder</key><string>file:///x/</string>
</dict>
</plist>"#
        )
    }

    fn song(dir: &Path) -> std::path::PathBuf {
        let f = dir.join("a song & more.mp3");
        std::fs::write(&f, b"x").unwrap();
        f
    }

    #[test]
    fn a_library_is_read() {
        let tmp = tempfile::tempdir().unwrap();
        let file = song(tmp.path());
        let am = parse(sample(&file).as_bytes()).unwrap();
        assert_eq!(am.all, ["xml:AAAA", "xml:BBBB"]);
        assert_eq!(am.skipped, 2, "one in the cloud, one video");
        let t = &am.tracks["xml:AAAA"];
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.bpm, t.duration_s), ("Salt & Neon <Dub>", "Mira Hölt", 124.0, 215.5));
        assert_eq!(t.path, file);
        assert!(t.available && !am.tracks["xml:BBBB"].available);
        assert_eq!(am.tracks["xml:BBBB"].path, Path::new("/nowhere/gone one.mp3"));
        let lists: Vec<_> = am.playlists.iter().map(|p| (p.name.as_str(), p.kind, p.parent.as_deref(), p.tracks.len())).collect();
        assert_eq!(lists, [("Sets", AmKind::Folder, None, 0), ("Friday", AmKind::Playlist, Some("xml:F"), 2), ("Loved", AmKind::Smart, None, 0)]);
        assert_eq!(am.node_tracks(Some("xml:F")), ["xml:BBBB", "xml:AAAA"]);
        assert!(am.playlists.iter().all(|p| !p.editable()), "a file cannot be edited in Music");
    }

    #[test]
    fn a_single_playlists_export_and_other_files() {
        let tmp = tempfile::tempdir().unwrap();
        let text = sample(&song(tmp.path())).replace("<key>Master</key><true/>", "");
        let am = parse(text.as_bytes()).unwrap();
        assert_eq!(am.all, ["xml:BBBB", "xml:AAAA"], "by Track ID");
        for bad in ["", "<DJ_PLAYLISTS/>", "<plist><dict><key>Tracks</key>", "<plist><array/></plist>", "<plist><dict/></plist>"] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn its_information_goes_with_the_track() {
        let tmp = tempfile::tempdir().unwrap();
        let am = parse(sample(&song(tmp.path())).as_bytes()).unwrap();
        let mut lib = Library::open(tmp.path()).unwrap();
        let r = lib.import_apple_music(&am, "xml:P", true);
        assert_eq!((r.ids.len(), r.added.len(), r.skipped), (1, 1, 1));
        let folder = lib.playlists.iter().find(|p| p.is_folder).unwrap();
        assert_eq!(folder.name, "iTunes");
        let t = lib.track(r.ids[0]).unwrap();
        assert_eq!((t.title.as_str(), t.year, t.rating, t.label.as_str(), t.bpm), ("Salt & Neon <Dub>", 2021, 4, "Peak", 124.0));

        // Edited here, then taken from iTunes again; the analysis and what iTunes lacks stay.
        let id = r.ids[0];
        let t = lib.track_mut(id).unwrap();
        (t.title, t.remixer, t.album, t.bpm, t.analyzed) = ("Mine".into(), "Me".into(), "Kept".into(), 123.9, true);
        assert_eq!(lib.itunes_info(&am, &[id, 77], false), 1);
        let t = lib.track(id).unwrap();
        assert_eq!((t.title.as_str(), t.remixer.as_str(), t.album.as_str(), t.bpm), ("Salt & Neon <Dub>", "Me", "Kept", 123.9));
    }

    #[test]
    fn a_dropped_playlist_never_replaces_one_of_the_same_name() {
        let tmp = tempfile::tempdir().unwrap();
        let am = parse(sample(&song(tmp.path())).as_bytes()).unwrap();
        let mut lib = Library::open(tmp.path()).unwrap();
        let mine = lib.create_node("Sets", 0, true);
        let r = lib.import_apple_music_to(&am, "xml:F", 0, false);
        assert!(r.node != 0 && r.node != mine);
        let list = lib.playlists.iter().find(|p| p.name == "Friday").unwrap();
        assert_eq!((list.parent, list.track_ids.clone()), (r.node, r.ids));
    }
}
