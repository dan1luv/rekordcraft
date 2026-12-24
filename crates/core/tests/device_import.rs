//! Import Playlist / Import Folder: a drive prepared on another computer comes into an empty
//! collection.

use rekordcraft_core::analysis::{Analysis, GridSection};
use rekordcraft_core::anlz::Cue;
use rekordcraft_core::device_import::{add, fetch, make_lists, pictures, plan, What};
use rekordcraft_core::device_update::Infos;
use rekordcraft_core::export::{device_library, export_to_device, ExportRequest};
use rekordcraft_core::library::{Library, Track};
use std::path::{Path, PathBuf};

fn analysis() -> Analysis {
    let mut a = Analysis { duration_s: 60.0, sample_rate: 44_100, bit_depth: 16, ..Default::default() };
    a.set_sections(&[GridSection { start_ms: 100.0, bpm: 126.0, number: 1 }]);
    a.three_band = vec![1; 60 * 150 * 3];
    a.three_band_preview = vec![1; 3600];
    a.detail = vec![1; 60 * 150];
    a.color_detail = vec![1; 60 * 150];
    a.preview = vec![1; 400];
    a.tiny_preview = vec![1; 100];
    a.color_preview = vec![1; 7200];
    a.wave = rekordcraft_core::analysis::WAVE;
    a.timeline = rekordcraft_core::analysis::TIMELINE;
    a
}

/// Another computer's library: a folder "Club" with "Warm up" and "Late/Peak", and "Loose",
/// of three tracks, exported to a drive. Its files are gone here.
fn drive(tmp: &Path) -> PathBuf {
    let mut lib = Library::open(&tmp.join("their lib")).unwrap();
    let music = tmp.join("their music");
    std::fs::create_dir_all(&music).unwrap();
    let ids: Vec<u32> = (0..3u8)
        .map(|n| {
            let path = music.join(format!("Song {n}.wav"));
            std::fs::write(&path, vec![n; 1000]).unwrap();
            let id = lib.add_track(Track {
                path,
                title: format!("Song {n}"),
                artist: "Someone".into(),
                album: "First".into(),
                key: "Am".into(),
                duration_s: 60.0,
                file_size: 1000,
                rating: 4,
                color: 2,
                tags: vec![9],
                rekordbox_id: Some("77".into()),
                cues: vec![Cue { comment: "Drop".into(), ..Cue::point(1, 1000) }],
                ..Default::default()
            });
            lib.store_analysis(id, &analysis()).unwrap();
            lib.apply_analysis(id, &analysis());
            id
        })
        .collect();
    let club = lib.create_node("Club", 0, true);
    let warm = lib.create_node("Warm up", club, false);
    let late = lib.create_node("Late", club, true);
    let peak = lib.create_node("Peak", late, false);
    let loose = lib.create_node("Loose", 0, false);
    lib.playlist_mut(warm).unwrap().track_ids = vec![ids[1], ids[0]];
    lib.playlist_mut(peak).unwrap().track_ids = vec![ids[2], ids[1]];
    lib.playlist_mut(loose).unwrap().track_ids = vec![ids[0]];
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(64, 64, image::Rgb([200, 10, 10])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    lib.set_playlist_artwork(warm, Some(png.get_ref())).unwrap();
    let usb = tmp.join("USB");
    let r = export_to_device(&lib, &usb, &ExportRequest { playlist_ids: vec![club, loose], ..Default::default() }, |_, _, _| {}).unwrap();
    assert!(r.errors.is_empty() && r.exported == 3, "{r:?}");
    std::fs::remove_dir_all(music).unwrap();
    usb
}

/// The whole import, as the app does it.
fn import(lib: &mut Library, usb: &Path, folder: &Path, what: What, name: Option<&str>) -> (usize, u32) {
    let p = plan(lib, &device_library(usb), what);
    let infos = Infos::read(usb);
    let mut ids = p.known.clone();
    for d in &p.copy {
        let (t, a) = fetch(usb, d, &infos, folder).unwrap();
        let (id, again) = add(lib, t, a).unwrap();
        assert!(!again, "the drive's analysis is whole");
        ids.insert(d.device_path.clone(), id);
    }
    let pics = pictures(usb, &p.playlists);
    (p.copy.len(), make_lists(lib, &p.playlists, &pics, name, "USB", &ids))
}

fn tree(lib: &Library, parent: u32, depth: usize) -> Vec<String> {
    let mut out = Vec::new();
    for p in lib.children(parent) {
        let titles: Vec<String> = p.track_ids.iter().map(|t| lib.track(*t).unwrap().title.replace("Song ", "")).collect();
        out.push(format!("{}{}{}", " ".repeat(depth), p.name, if p.is_folder { "/".into() } else { format!(": {}", titles.join(",")) }));
        out.extend(tree(lib, p.id, depth + 1));
    }
    out
}

#[test]
fn a_playlist_brings_its_tracks_with_grid_and_cues() {
    let tmp = tempfile::tempdir().unwrap();
    let usb = drive(tmp.path());
    let mut lib = Library::open(&tmp.path().join("lib")).unwrap();
    lib.create_playlist("Mine");
    let folder = tmp.path().join("Imported");
    let i = device_library(&usb).playlists.iter().position(|p| p.name == "Warm up").unwrap();
    let (copied, list) = import(&mut lib, &usb, &folder, What::Playlist(i), None);
    assert_eq!(copied, 2);
    assert_eq!(tree(&lib, 0, 0), ["Warm up: 1,0", "Mine: "]);
    assert!(lib.playlist_artwork_path(list).is_file());
    let t = lib.tracks.iter().find(|t| t.title == "Song 1").unwrap().clone();
    assert_eq!(t.path, folder.canonicalize().unwrap().join("Someone/First/Song 1.wav"));
    assert_eq!(std::fs::read(&t.path).unwrap(), vec![1; 1000]);
    assert_eq!((t.rating, t.color, t.key.as_str(), t.bpm, t.analyzed), (4, 2, "Am", 126.0, true));
    assert_eq!((t.cues.len(), t.cues[0].comment.as_str()), (1, "Drop"));
    // What only their library knows stays behind.
    assert_eq!((t.tags.len(), &t.rekordbox_id), (0, &None));
    let a = lib.load_analysis(t.id).unwrap();
    assert_eq!((a.sections()[0].start_ms.round(), a.sections()[0].bpm, a.three_band.len()), (100.0, 126.0, 60 * 150 * 3));

    // Once more: the tracks are known, the list gets a name of its own.
    let (copied, _) = import(&mut lib, &usb, &folder, What::Playlist(i), None);
    assert_eq!((copied, lib.tracks.len()), (0, 2));
    assert_eq!(tree(&lib, 0, 0), ["Warm up (USB): 1,0", "Warm up: 1,0", "Mine: "]);
}

#[test]
fn a_folder_keeps_its_tree() {
    let tmp = tempfile::tempdir().unwrap();
    let usb = drive(tmp.path());
    let mut lib = Library::open(&tmp.path().join("lib")).unwrap();
    let folder = tmp.path().join("Imported");
    import(&mut lib, &usb, &folder, What::Folder(&["Club".into()]), Some("Club"));
    assert_eq!(tree(&lib, 0, 0), ["Club/", " Warm up: 1,0", " Late/", "  Peak: 2,1"]);
    import(&mut lib, &usb, &folder, What::Folder(&[]), Some("USB"));
    assert_eq!(tree(&lib, 0, 0)[..3], ["USB/", " Club/", "  Warm up: 1,0"]);
    assert!(tree(&lib, 0, 0).contains(&" Loose: 0".to_string()));
    assert_eq!(lib.tracks.len(), 3);
}

#[test]
fn files_in_the_way_are_kept_and_bad_paths_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let usb = drive(tmp.path());
    let folder = tmp.path().join("Imported");
    std::fs::create_dir_all(folder.join("Someone/First")).unwrap();
    std::fs::write(folder.join("Someone/First/Song 0.wav"), "another song").unwrap();
    let infos = Infos::read(&usb);
    let mut d = device_library(&usb).tracks.into_iter().find(|t| t.meta.title == "Song 0").unwrap();
    for _ in 0..2 {
        // The second time the copy of the first is used.
        let (t, _) = fetch(&usb, &d, &infos, &folder).unwrap();
        assert!(t.path.ends_with("Someone/First/Song 0 (2).wav"), "{:?}", t.path);
    }
    assert_eq!(std::fs::read_dir(folder.join("Someone/First")).unwrap().count(), 2);
    assert_eq!(std::fs::read(folder.join("Someone/First/Song 0.wav")).unwrap(), b"another song");
    // Without its analysis the track comes, to be analysed here.
    let mut lib = Library::open(&tmp.path().join("lib")).unwrap();
    d.analyze_path.clear();
    let (t, a) = fetch(&usb, &d, &infos, &folder).unwrap();
    assert!(add(&mut lib, t, a).unwrap().1);
    assert_eq!(lib.tracks[0].cues.len(), 1);
    std::fs::write(tmp.path().join("secret.wav"), "x").unwrap();
    d.device_path = "/Contents/../../secret.wav".into();
    assert!(fetch(&usb, &d, &infos, &folder).is_err());
}
