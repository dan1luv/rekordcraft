//! End-to-end: import audio, export to a fake device, read everything back with rekordcrate.

use binrw::BinRead;
use rekordcrate::pdb::{Header, PageType};
use rekordcraft_core::export::{export_to_device, ExportRequest};
use rekordcraft_core::library::Library;
use rekordcraft_core::pdb::{Database, PlaylistNode, TrackRow};
use std::io::Cursor;
use std::path::Path;

fn write_wav(path: &Path, seconds: f32, bpm: f32) {
    let sr = 44_100u32;
    let n = (seconds * sr as f32) as usize;
    let period = 60.0 / bpm * sr as f32;
    let mut data = Vec::with_capacity(n * 2);
    for i in 0..n {
        let phase = (i as f32 % period) / sr as f32;
        let kick = (2.0 * std::f32::consts::PI * 55.0 * phase).sin() * (-phase * 30.0).exp();
        let s = (kick * 0.8 * 32767.0) as i16;
        data.extend(s.to_le_bytes());
    }
    let mut f = Vec::new();
    f.extend(b"RIFF");
    f.extend((36 + data.len() as u32).to_le_bytes());
    f.extend(b"WAVEfmt ");
    f.extend(16u32.to_le_bytes());
    f.extend(1u16.to_le_bytes());
    f.extend(1u16.to_le_bytes());
    f.extend(sr.to_le_bytes());
    f.extend((sr * 2).to_le_bytes());
    f.extend(2u16.to_le_bytes());
    f.extend(16u16.to_le_bytes());
    f.extend(b"data");
    f.extend((data.len() as u32).to_le_bytes());
    f.extend(data);
    std::fs::write(path, f).unwrap();
}

/// Every present row of every table, as debug strings, keyed by table.
fn read_rows(pdb: &[u8]) -> Vec<(PageType, String)> {
    let mut r = Cursor::new(pdb);
    let header = Header::read(&mut r).expect("header");
    let mut out = Vec::new();
    for table in &header.tables {
        let pages = header
            .read_pages(&mut r, binrw::Endian::Little, (&table.first_page, &table.last_page))
            .expect("pages");
        for page in pages {
            for group in &page.row_groups {
                for row in group.present_rows() {
                    out.push((table.page_type, format!("{row:?}")));
                }
            }
        }
    }
    out
}

fn count(rows: &[(PageType, String)], t: PageType) -> usize {
    rows.iter().filter(|(p, _)| *p == t).count()
}

#[test]
fn import_analyze_export_read_back() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    std::fs::create_dir_all(&music).unwrap();
    for (name, bpm) in [("Kick 120", 120.0), ("Kick 128", 128.0), ("Ёлка 140", 140.0)] {
        write_wav(&music.join(format!("{name}.wav")), 12.0, bpm);
    }

    let mut lib = Library::open(&tmp.path().join("lib")).unwrap();
    let ids = lib.import_paths(std::slice::from_ref(&music));
    assert_eq!(ids.len(), 3);
    let folder = lib.create_node("Club", 0, true);
    let pl = lib.create_node("Warmup", folder, false);
    lib.playlist_mut(pl).unwrap().track_ids = ids.clone();
    // A cover for the first track, as the importer would cache it.
    let cover = image::RgbImage::from_fn(240, 240, |x, y| image::Rgb([x as u8, y as u8, 90]));
    let mut jpg = Vec::new();
    image::DynamicImage::ImageRgb8(cover).write_to(&mut Cursor::new(&mut jpg), image::ImageFormat::Jpeg).unwrap();
    std::fs::create_dir_all(lib.artwork_path(ids[0]).parent().unwrap()).unwrap();
    std::fs::write(lib.artwork_path(ids[0]), jpg).unwrap();
    lib.track_mut(ids[0]).unwrap().has_artwork = true;
    lib.track_mut(ids[1]).unwrap().cues = vec![
        rekordcraft_core::anlz::Cue { hot_cue: 1, time_ms: 500, loop_end_ms: Some(1000), comment: "Intro".into() },
        rekordcraft_core::anlz::Cue { hot_cue: 0, time_ms: 2000, loop_end_ms: Some(4000), comment: String::new() },
    ];

    // A Hot Cue Bank List with the hot cue of the second track.
    let bank = lib.create_bank("Drops");
    let cues = lib.hot_cue_entries(ids[1]);
    assert_eq!(lib.add_to_bank(bank, cues), 1, "memory cues are not hot cues");

    let device = tmp.path().join("USB");
    std::fs::create_dir_all(device.join("PIONEER/rekordbox")).unwrap();
    // A journal left behind by rekordbox must not be replayed onto the new library.
    std::fs::write(device.join("PIONEER/rekordbox/exportSyncCore.db-wal"), vec![0x5au8; 70_000]).unwrap();
    let report = export_to_device(
        &lib,
        &device,
        &ExportRequest { track_ids: vec![], playlist_ids: vec![folder], bank_ids: vec![bank], ..Default::default() },
        |_, _, _| {},
    )
    .unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.exported, 3);
    // Reading the drive back finds everything that was exported.
    assert!(report.check.ok(), "{:?}", report.check.problems);
    assert_eq!((report.check.tracks, report.check.playlists, report.check.banks), (3, 1, 1));
    let back = rekordcraft_core::pdb::read_contents(&std::fs::read(device.join("PIONEER/rekordbox/export.pdb")).unwrap());
    assert_eq!(back.banks[0].0, "Drops");
    assert_eq!(back.banks[0].1.iter().map(|s| (s.1, s.2)).collect::<Vec<_>>(), vec![(500, Some(1000))]);

    let pdb = std::fs::read(device.join("PIONEER/rekordbox/export.pdb")).unwrap();
    let rows = read_rows(&pdb);
    assert_eq!(count(&rows, PageType::Tracks), 3);
    assert_eq!(count(&rows, PageType::PlaylistTree), 2, "folder + playlist");
    assert_eq!(count(&rows, PageType::Artwork), 1);
    let art: Vec<&String> = rows.iter().filter(|(p, _)| *p == PageType::Artwork).map(|(_, s)| s).collect();
    let art_path = art[0].split('"').nth(1).unwrap().trim_start_matches('/').to_string();
    assert!(device.join(&art_path).exists(), "{art_path}");
    assert!(device.join(art_path.replace(".jpg", "_m.jpg")).exists());
    assert_eq!(count(&rows, PageType::PlaylistEntries), 3);
    assert_eq!(count(&rows, PageType::Colors), 8);
    assert_eq!(count(&rows, PageType::Columns), 27);
    let tracks: Vec<&String> = rows.iter().filter(|(p, _)| *p == PageType::Tracks).map(|(_, s)| s).collect();
    assert!(tracks.iter().any(|s| s.contains("Ёлка 140")), "{tracks:#?}");
    assert!(tracks.iter().any(|s| s.contains("/Contents/UnknownArtist/UnknownAlbum/Kick 128.wav")));

    // Every track's audio and analysis files exist and parse.
    for t in &tracks {
        let start = t.find("/PIONEER/USBANLZ/").unwrap();
        let rel = &t[start + 1..t[start..].find(".DAT").unwrap() + start + 4];
        for ext in ["DAT", "EXT"] {
            let p = device.join(rel.replace(".DAT", &format!(".{ext}")));
            let bytes = std::fs::read(&p).unwrap_or_else(|_| panic!("missing {}", p.display()));
            // rekordcrate 0.3 cannot read rekordbox 7.3's cue entries (nor ours, which follow
            // them), so check the section chain instead: PMAI, then sections that end exactly
            // at the end of the file.
            assert_eq!(&bytes[..4], b"PMAI");
            let total = u32::from_be_bytes(bytes[8..12].try_into().unwrap()) as usize;
            assert_eq!(total, bytes.len());
            let mut o = 0x1c;
            while o < bytes.len() {
                o += u32::from_be_bytes(bytes[o + 8..o + 12].try_into().unwrap()) as usize;
            }
            assert_eq!(o, bytes.len(), "{}", p.display());
        }
    }
    assert!(device.join("Contents/UnknownArtist/UnknownAlbum/Kick 120.wav").exists());

    // 3-band waveform file next to the others.
    let t0 = tracks[0];
    let start = t0.find("/PIONEER/USBANLZ/").unwrap();
    let rel = &t0[start + 1..t0[start..].find(".DAT").unwrap() + start + 4];
    let two = std::fs::read(device.join(rel.replace(".DAT", ".2EX"))).unwrap();
    assert_eq!(&two[..4], b"PMAI");
    let tags: Vec<&[u8]> = {
        let mut o = 0x1c;
        let mut v = Vec::new();
        while o < two.len() {
            v.push(&two[o..o + 4]);
            o += u32::from_be_bytes(two[o + 8..o + 12].try_into().unwrap()) as usize;
        }
        v
    };
    assert_eq!(tags, vec![&b"PPTH"[..], b"PWV7", b"PWV6", b"PWVC", b"PVDI"]);
    assert!(device.join("PIONEER/rekordbox/exportExt.pdb").exists());

    // The library newer players read: encrypted, same contents, no journal files left over.
    for name in ["exportLibrary.db", "exportSyncCore.db"] {
        let p = device.join("PIONEER/rekordbox").join(name);
        assert!(!device.join(format!("PIONEER/rekordbox/{name}-wal")).exists());
        assert_ne!(&std::fs::read(&p).unwrap()[..16], b"SQLite format 3\0", "{name} must be encrypted");
        let c = rekordcraft_core::onelib::open(&p).unwrap();
        let n = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(n("select count(*) from content"), 3);
        assert_eq!(n("select count(*) from playlist"), 2);
        assert_eq!(n("select count(*) from playlist_content"), 3);
        assert_eq!(n("select count(*) from hotCueBankList"), 1);
        assert_eq!(n("select count(*) from hotCueBankList_cue"), 1);
        assert_eq!(n("select inUsec from cue"), 500_000);
        assert_eq!(n("select count(*) from content c join image i on c.image_id = i.image_id"), 1);
        assert_eq!(n("select numberOfContents from property"), 3);
        let path: String = c.query_row("select path from content where title like 'Kick 128%'", [], |r| r.get(0)).unwrap();
        assert_eq!(path, "/Contents/UnknownArtist/UnknownAlbum/Kick 128.wav");
    }

    // A player records history into export.pdb; the next export must keep it, and the app
    // can map it back to the source files.
    let mut manifest = rekordcraft_core::export::DeviceManifest::load(&device);
    manifest.history = vec![rekordcraft_core::export::DeviceHistory {
        name: "HISTORY 001".into(),
        tracks: vec![manifest.tracks[2].device_path.clone(), manifest.tracks[0].device_path.clone()],
    }];
    let db = rekordcraft_core::export::build_database(&manifest, "2026-12-03");
    std::fs::write(device.join("PIONEER/rekordbox/export.pdb"), db.to_bytes()).unwrap();
    let hist_rows = read_rows(&std::fs::read(device.join("PIONEER/rekordbox/export.pdb")).unwrap());
    assert_eq!(count(&hist_rows, PageType::HistoryPlaylists), 1);
    assert_eq!(count(&hist_rows, PageType::HistoryEntries), 2);

    // A second export adds to the device instead of replacing it.
    let more = lib.import_paths(&[music.join("Kick 120.wav")]);
    assert!(more.is_empty(), "same file must not be imported twice");
    let report = export_to_device(&lib, &device, &ExportRequest { track_ids: vec![ids[0]], playlist_ids: vec![], ..Default::default() }, |_, _, _| {})
        .unwrap();
    assert_eq!(report.device_tracks, 3);
    assert_eq!(report.copied, 0);
    let history = rekordcraft_core::export::device_history(&device);
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].0, "HISTORY 001");
    assert_eq!(history[0].1, vec![manifest.tracks[2].source.clone(), manifest.tracks[0].source.clone()]);

    // Removing a track from the device deletes its files and rewrites the database.
    let gone: std::collections::HashSet<String> =
        ["/Contents/UnknownArtist/UnknownAlbum/Kick 120.wav".to_string()].into();
    let m = rekordcraft_core::export::remove_from_device(&device, &gone, &[]).unwrap();
    assert_eq!(m.tracks.len(), 2);
    assert!(!device.join("Contents/UnknownArtist/UnknownAlbum/Kick 120.wav").exists());
    let rows = read_rows(&std::fs::read(device.join("PIONEER/rekordbox/export.pdb")).unwrap());
    assert_eq!(count(&rows, PageType::Tracks), 2);
    assert_eq!(count(&rows, PageType::PlaylistEntries), 2);
}

#[test]
fn many_rows_span_pages() {
    let mut db = Database { today: "2026-12-03".into(), ..Default::default() };
    for i in 1..=700u32 {
        db.artists.insert(i, format!("Artist number {i}"));
        db.tracks.push(TrackRow {
            id: i,
            title: format!("Track {i} — a reasonably long title to fill pages"),
            artist_id: i,
            file_path: format!("/Contents/Artist number {i}/UnknownAlbum/{i}.mp3"),
            filename: format!("{i}.mp3"),
            file_type: 1,
            ..Default::default()
        });
    }
    db.playlists.push(PlaylistNode {
        id: 1,
        parent_id: 0,
        sort_order: 0,
        is_folder: false,
        name: "All".into(),
        track_ids: (1..=700).collect(),
    });
    let bytes = db.to_bytes();
    assert_eq!(bytes.len() % 4096, 0);
    let rows = read_rows(&bytes);
    assert_eq!(count(&rows, PageType::Tracks), 700);
    assert_eq!(count(&rows, PageType::Artists), 700);
    assert_eq!(count(&rows, PageType::PlaylistEntries), 700);
}

#[test]
fn sync_follows_the_collection() {
    use rekordcraft_core::export::{sync_device, sync_plan, DeviceManifest};
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    std::fs::create_dir_all(&music).unwrap();
    for (name, bpm) in [("A", 120.0), ("B", 124.0), ("C", 128.0), ("D", 132.0)] {
        write_wav(&music.join(format!("{name}.wav")), 6.0, bpm);
    }
    let mut lib = Library::open(&tmp.path().join("lib")).unwrap();
    let ids = lib.import_paths(std::slice::from_ref(&music));
    let (a, b, c, d) = (ids[0], ids[1], ids[2], ids[3]);
    let keep = lib.create_node("Keep", 0, false);
    let gone = lib.create_node("Gone", 0, false);
    lib.playlist_mut(keep).unwrap().track_ids = vec![a, b];
    lib.playlist_mut(gone).unwrap().track_ids = vec![c];
    let dev = tmp.path().join("usb");
    std::fs::create_dir_all(&dev).unwrap();
    // Both playlists and, on its own, track D.
    let req = ExportRequest { track_ids: vec![d], playlist_ids: vec![keep, gone], ..Default::default() };
    export_to_device(&lib, &dev, &req, |_, _, _| {}).unwrap();
    assert_eq!(DeviceManifest::load(&dev).tracks.len(), 4);

    // In the collection: B leaves "Keep", C joins it, "Gone" is deleted.
    lib.playlist_mut(keep).unwrap().track_ids = vec![a, c];
    lib.delete_node(gone);
    let plan = sync_plan(&lib, &dev, &[]);
    assert_eq!(plan.playlist_ids, vec![keep]);
    assert_eq!(plan.remove_playlists, vec![(vec![], "Gone".to_string())]);
    assert_eq!(plan.remove_tracks.len(), 1, "{:?}", plan.remove_tracks);
    assert!(plan.remove_tracks[0].ends_with("/B.wav"));
    assert_eq!(plan.new_tracks, 0);
    let b_file = dev.join(plan.remove_tracks[0].trim_start_matches('/'));
    assert!(b_file.is_file());
    sync_device(&lib, &dev, &plan, false, |_, _, _| {}).unwrap();

    let m = DeviceManifest::load(&dev);
    let names: Vec<&str> = m.tracks.iter().map(|t| t.device_path.rsplit('/').next().unwrap()).collect();
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(names.contains(&"D.wav"), "a loose track stays: {names:?}");
    assert!(!b_file.exists());
    assert_eq!(m.playlists.len(), 1);
    assert_eq!(m.playlists[0].tracks.iter().map(|t| t.rsplit('/').next().unwrap()).collect::<Vec<_>>(), vec!["A.wav", "C.wav"]);
    // Nothing left to do.
    assert!(sync_plan(&lib, &dev, &[]).remove_tracks.is_empty());
}
