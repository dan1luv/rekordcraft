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
    // A picture on the playlist.
    let mut png = Vec::new();
    image::RgbImage::from_pixel(300, 200, image::Rgb([200, 30, 60])).write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    lib.set_playlist_artwork(pl, Some(&png)).unwrap();
    lib.track_mut(ids[1]).unwrap().cues = vec![
        rekordcraft_core::anlz::Cue { hot_cue: 1, time_ms: 500, loop_end_ms: Some(1000), comment: "Intro".into(), active_loop: false, color: 0 },
        rekordcraft_core::anlz::Cue { hot_cue: 0, time_ms: 2000, loop_end_ms: Some(4000), comment: String::new(), active_loop: true, color: 0 },
    ];

    // A Hot Cue Bank List in a folder, with a picture and the hot cue of the second track on C.
    let night = lib.create_bank_node("Night", 0, true);
    let bank = lib.create_bank_node("Drops", night, false);
    lib.set_bank_artwork(bank, Some(&png)).unwrap();
    let cues = lib.hot_cue_entries(ids[1]);
    assert_eq!(lib.add_to_bank(bank, cues), 1, "memory cues are not hot cues");
    lib.bank_mut(bank).unwrap().swap(1, 3);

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
    assert_eq!((back.banks[0].folder.clone(), back.banks[0].name.as_str()), (vec!["Night".to_string()], "Drops"));
    assert_eq!(back.banks[0].slots.iter().map(|s| (s.0, s.2, s.3)).collect::<Vec<_>>(), vec![(3, 500, Some(1000))]);

    let pdb = std::fs::read(device.join("PIONEER/rekordbox/export.pdb")).unwrap();
    let rows = read_rows(&pdb);
    assert_eq!(count(&rows, PageType::Tracks), 3);
    assert_eq!(count(&rows, PageType::PlaylistTree), 2, "folder + playlist");
    assert_eq!(count(&rows, PageType::Artwork), 2, "a track's and the playlist's");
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
    let mut pcpt = Vec::new();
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
            // The cue entries alone do parse: keep them to check the active loop below.
            if ext == "DAT" {
                for at in bytes.windows(4).enumerate().filter(|(_, w)| *w == b"PCPT").map(|(i, _)| i) {
                    pcpt.push(rekordcraft_core_test_cue(&bytes[at..]));
                }
            }
        }
    }
    // The memory loop marked active has PCPT status 4; the other cues 0.
    let active: Vec<_> = pcpt.iter().filter(|c| c.status == 4).collect();
    assert_eq!(active.len(), 1, "{pcpt:?}");
    assert_eq!((active[0].hot_cue, active[0].time, active[0].loop_time), (0, 2000, 4000));
    assert!(pcpt.iter().all(|c| c.status == 0 || c.status == 4));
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
        assert_eq!(n("select count(*) from hotCueBankList"), 2, "folder + list");
        assert_eq!(n("select count(*) from hotCueBankList l join hotCueBankList f on f.hotCueBankList_id = l.hotCueBankList_id_parent join image i on i.image_id = l.image_id where f.attribute = 1 and l.name = 'Drops'"), 1);
        assert_eq!(n("select sequenceNo from hotCueBankList_cue"), 3, "pad C");
        assert_eq!(n("select count(*) from hotCueBankList_cue"), 1);
        assert_eq!(n("select inUsec from cue"), 500_000);
        assert_eq!(n("select count(*) from content c join image i on c.image_id = i.image_id"), 1);
        let picture: String = c.query_row("select i.path from playlist p join image i on p.image_id = i.image_id where p.name = 'Warmup'", [], |r| r.get(0)).unwrap();
        assert!(device.join(picture.trim_start_matches('/')).exists(), "{picture}");
        assert!(device.join(picture.trim_start_matches('/').replace(".jpg", "_m.jpg")).exists());
        assert_eq!(n("select count(*) from playlist where image_id is not null"), 1, "not the folder");
        assert_eq!(n("select numberOfContents from property"), 3);
        let path: String = c.query_row("select path from content where title like 'Kick 128%'", [], |r| r.get(0)).unwrap();
        assert_eq!(path, "/Contents/UnknownArtist/UnknownAlbum/Kick 128.wav");
        // The track rows carry the same masterContentId, masterDbId and analysedBits as the
        // library (as on rekordbox's exports), the date added in string slot 15 (what the
        // players show as DATE ADDED) and KUVO publishing on in slot 6.
        let mut st = c.prepare("select content_id, masterContentId, masterDbId, analysedBits, dateAdded from content").unwrap();
        let content: Vec<(i64, i64, i64, i64, String)> =
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap().map(Result::unwrap).collect();
        for (id, master_content, master_db, bits, added) in content {
            let row = tracks.iter().find(|t| t.contains(&format!(" id: TrackId({id}),"))).unwrap_or_else(|| panic!("track {id}"));
            let field = |name: &str| row.split(&format!(" {name}: ")).nth(1).unwrap().split(',').next().unwrap().to_string();
            assert_eq!(field("unknown2"), master_content.to_string());
            assert_eq!(i64::from(field("unknown3").parse::<u16>().unwrap()) | i64::from(field("unknown4").parse::<u16>().unwrap()) << 16, master_db);
            assert_eq!(field("unknown5"), bits.to_string());
            assert!(!added.is_empty());
            assert!(field("analyze_date").contains(&format!("\"{added}\"")), "slot 15 is the date added: {row}");
            assert!(field("kuvo_public").contains("\"ON\""), "{row}");
            assert!(field("autoload_hotcues").contains("\"ON\""), "{row}");
        }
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

    // The same drive as if rekordbox had written it (no manifest): the next export keeps its
    // playlist's picture.
    std::fs::remove_file(device.join("PIONEER/rekordcraft.json")).unwrap();
    let other = lib.create_playlist("Other");
    lib.playlist_mut(other).unwrap().track_ids = vec![ids[0]];
    export_to_device(&lib, &device, &ExportRequest { playlist_ids: vec![other], ..Default::default() }, |_, _, _| {}).unwrap();
    let c = rekordcraft_core::onelib::open(&device.join("PIONEER/rekordbox/exportLibrary.db")).unwrap();
    let mut st = c.prepare("select p.name from playlist p join image i on p.image_id = i.image_id").unwrap();
    let with_picture: Vec<String> = st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(with_picture, ["Warmup"]);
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
        artwork_id: 0,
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
#[test]
fn export_reports_and_skips_only_failed_tracks() {
    use rekordcraft_core::export::DeviceManifest;

    let tmp = tempfile::tempdir().unwrap();
    let paths = ["A.wav", "B.wav", "C.wav"].map(|name| tmp.path().join(name));
    for path in &paths {
        write_wav(path, 6.0, 120.0);
    }
    let mut lib = Library::open(&tmp.path().join("lib")).unwrap();
    let ids = lib.import_paths(&paths);
    let [a, b, c]: [u32; 3] = ids.try_into().unwrap();
    let keep = lib.create_node("Keep", 0, false);
    lib.playlist_mut(keep).unwrap().track_ids = vec![a, b];
    let dev = tmp.path().join("usb");
    std::fs::create_dir(&dev).unwrap();
    let req = ExportRequest { playlist_ids: vec![keep], ..Default::default() };
    export_to_device(&lib, &dev, &req, |_, _, _| {}).unwrap();
    let original = DeviceManifest::load(&dev).playlists.remove(0).tracks;

    // A fails to export even though its previous export still exists.
    std::fs::remove_file(&paths[0]).unwrap();
    lib.playlist_mut(keep).unwrap().track_ids = vec![a, c];
    let incomplete = lib.create_node("Incomplete", 0, false);
    lib.playlist_mut(incomplete).unwrap().track_ids = vec![c, a];
    let complete = lib.create_node("Complete", 0, false);
    lib.playlist_mut(complete).unwrap().track_ids = vec![c];
    let req = ExportRequest {
        playlist_ids: vec![keep, incomplete, complete],
        ..Default::default()
    };
    let report = export_to_device(&lib, &dev, &req, |_, _, _| {}).unwrap();
    assert_eq!(report.errors.len(), 3);
    assert!(report.errors[0].contains("A.wav"), "{:?}", report.errors);
    let manifest = DeviceManifest::load(&dev);
    let kept = manifest.playlists.iter().find(|p| p.name == "Keep").unwrap();
    assert_eq!(kept.tracks.len(), 1);
    assert!(kept.tracks[0].ends_with("/C.wav"));
    for path in &original {
        assert!(dev.join(path.trim_start_matches('/')).is_file());
    }
    let partial = manifest.playlists.iter().find(|p| p.name == "Incomplete").unwrap();
    assert_eq!(partial.tracks, kept.tracks);
    for name in ["Keep", "Incomplete"] {
        assert!(report.errors.iter().any(|e| e.contains(name) && e.contains("A.wav")));
    }
    let completed = manifest.playlists.iter().find(|p| p.name == "Complete").unwrap();
    assert_eq!(completed.tracks.len(), 1);
    assert!(completed.tracks[0].ends_with("/C.wav"));
}

#[test]
fn names_differing_only_in_case_get_their_own_files() {
    use rekordcraft_core::export::DeviceManifest;

    // FAT32 and exFAT ignore case: Track.wav and track.wav would be one file on the drive.
    let tmp = tempfile::tempdir().unwrap();
    let paths = [tmp.path().join("a/Track.wav"), tmp.path().join("b/track.wav")];
    for path in &paths {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_wav(path, 6.0, 120.0);
    }
    let mut lib = Library::open(&tmp.path().join("lib")).unwrap();
    let ids = lib.import_paths(&paths);
    let list = lib.create_node("Both", 0, false);
    lib.playlist_mut(list).unwrap().track_ids = ids;
    let dev = tmp.path().join("usb");
    std::fs::create_dir(&dev).unwrap();
    let req = ExportRequest { playlist_ids: vec![list], ..Default::default() };
    export_to_device(&lib, &dev, &req, |_, _, _| {}).unwrap();
    let tracks = DeviceManifest::load(&dev).playlists.remove(0).tracks;
    assert_eq!(tracks.len(), 2);
    assert_ne!(tracks[0].to_lowercase(), tracks[1].to_lowercase(), "{tracks:?}");
}

// ---------------------------------------------------------------------------------------------
// Drives rekordbox wrote (stage 01-keep-rekordbox-library)
// ---------------------------------------------------------------------------------------------

/// A library with two tagged tracks in Club/Warmup and a bank, exported to `USB`, then made
/// to look like rekordbox wrote it (no rekordcraft manifest).
fn rekordbox_drive(tmp: &Path) -> (Library, std::path::PathBuf, Vec<u32>) {
    let music = tmp.join("music");
    std::fs::create_dir_all(&music).unwrap();
    for (name, bpm) in [("Kick 120", 120.0), ("Kick 128", 128.0)] {
        write_wav(&music.join(format!("{name}.wav")), 4.0, bpm);
    }
    let mut lib = Library::open(&tmp.join("lib")).unwrap();
    let ids = lib.import_paths(std::slice::from_ref(&music));
    {
        let t = lib.track_mut(ids[0]).unwrap();
        t.artist = "Artist A".into();
        t.album = "Album A".into();
        t.album_artist = "Album Artist".into();
        t.genre = "Techno".into();
        t.label = "Label L".into();
        t.remixer = "Remixer R".into();
        t.comment = "Comment C".into();
        t.key = "8A".into();
        t.color = 3;
        t.rating = 4;
        t.year = 2021;
    }
    lib.track_mut(ids[1]).unwrap().cues =
        vec![rekordcraft_core::anlz::Cue { hot_cue: 1, time_ms: 500, loop_end_ms: Some(1000), comment: "Intro".into(), active_loop: false, color: 0 }];
    let folder = lib.create_node("Club", 0, true);
    let pl = lib.create_node("Warmup", folder, false);
    lib.playlist_mut(pl).unwrap().track_ids = ids.clone();
    let bank = lib.create_bank("Drops");
    let cues = lib.hot_cue_entries(ids[1]);
    lib.add_to_bank(bank, cues);
    let device = tmp.join("USB");
    std::fs::create_dir_all(&device).unwrap();
    let req = ExportRequest { playlist_ids: vec![folder], bank_ids: vec![bank], camelot_keys: true, ..Default::default() };
    let report = export_to_device(&lib, &device, &req, |_, _, _| {}).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    std::fs::remove_file(device.join("PIONEER/rekordcraft.json")).unwrap();
    (lib, device, ids)
}

fn pdb_of(device: &Path) -> Vec<u8> {
    std::fs::read(device.join("PIONEER/rekordbox/export.pdb")).unwrap()
}

fn backups(device: &Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(device.join("PIONEER/rekordbox"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("backup-"))
        .collect()
}

/// Everything about a track row that must survive adoption.
fn row_key(t: &rekordcraft_core::pdb::TrackInfo) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        t.file_path, t.title, t.artist, t.album, t.album_artist, t.genre, t.label, t.remixer, t.key, t.bpm,
        t.duration_s, t.rating, t.color, t.year, t.comment, t.analyze_path, t.artwork, t.sample_rate, t.file_size, t.date_added
    )
}

#[test]
fn rekordbox_drive_is_browsed_from_its_pdb() {
    let tmp = tempfile::tempdir().unwrap();
    let (_lib, device, _) = rekordbox_drive(tmp.path());
    let m = rekordcraft_core::export::device_library(&device);
    assert_eq!(m.tracks.len(), 2);
    assert!(m.tracks.iter().all(|t| t.from_rekordbox));
    let a = m.tracks.iter().find(|t| t.meta.artist == "Artist A").expect("artist read");
    assert_eq!((a.meta.album.as_str(), a.meta.genre.as_str(), a.meta.label.as_str()), ("Album A", "Techno", "Label L"));
    assert_eq!((a.meta.color, a.meta.rating), (3, 4));
    assert!(a.bpm > 100.0, "{}", a.bpm);
    assert_eq!(a.source, device.join(a.device_path.trim_start_matches('/')));
    assert_eq!(m.playlists.len(), 1);
    assert_eq!((m.playlists[0].folder.clone(), m.playlists[0].name.as_str()), (vec!["Club".to_string()], "Warmup"));
    assert_eq!(m.playlists[0].tracks.len(), 2);
    assert_eq!(m.hot_cue_banks.len(), 1);
    assert_eq!(m.hot_cue_banks[0].entries.len(), 1);
}

#[test]
fn export_adopts_rekordbox_library() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut lib, device, _) = rekordbox_drive(tmp.path());
    let old_pdb = pdb_of(&device);
    let mut old: Vec<String> = rekordcraft_core::pdb::read_tracks(&old_pdb).iter().map(row_key).collect();
    old.sort();
    let old_contents = rekordcraft_core::pdb::read_contents(&old_pdb);

    let extra = tmp.path().join("extra");
    std::fs::create_dir_all(&extra).unwrap();
    write_wav(&extra.join("New 130.wav"), 4.0, 130.0);
    let new_ids = lib.import_paths(&[extra]);
    let req = ExportRequest { track_ids: new_ids, ..Default::default() };
    let report = export_to_device(&lib, &device, &req, |_, _, _| {}).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(report.check.ok(), "{:?}", report.check.problems);
    assert_eq!(report.device_tracks, 3);

    // The databases as they were are kept, once.
    let b = backups(&device);
    assert_eq!(b.len(), 1);
    assert_eq!(std::fs::read(b[0].join("export.pdb")).unwrap(), old_pdb);
    assert!(b[0].join("exportExt.pdb").exists());

    let new_pdb = pdb_of(&device);
    let after = rekordcraft_core::pdb::read_tracks(&new_pdb);
    let mut kept: Vec<String> = after.iter().filter(|t| !t.file_path.contains("New 130")).map(row_key).collect();
    kept.sort();
    assert_eq!(kept, old);
    assert!(after.iter().any(|t| t.file_path.contains("New 130")));

    let path_of = |c: &rekordcraft_core::pdb::DeviceContents, ids: &[u32]| ids.iter().map(|i| c.tracks[i].clone()).collect::<Vec<_>>();
    let new_contents = rekordcraft_core::pdb::read_contents(&new_pdb);
    let warmup = |c: &rekordcraft_core::pdb::DeviceContents| {
        let p = c.playlists.iter().find(|p| p.3 == "Warmup").expect("Warmup kept");
        path_of(c, &p.4)
    };
    assert_eq!(warmup(&new_contents), warmup(&old_contents));
    assert_eq!(new_contents.banks.len(), 1);
    assert_eq!(new_contents.banks[0].slots.len(), 1);
    assert_eq!(
        new_contents.tracks[&new_contents.banks[0].slots[0].1],
        old_contents.tracks[&old_contents.banks[0].slots[0].1]
    );

    // Now a rekordcraft drive: another export makes no second backup.
    assert!(device.join("PIONEER/rekordcraft.json").exists());
    export_to_device(&lib, &device, &ExportRequest::default(), |_, _, _| {}).unwrap();
    assert_eq!(backups(&device).len(), 1);
}

#[test]
fn same_song_on_rekordbox_drive_is_not_copied_again() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut lib, device, ids) = rekordbox_drive(tmp.path());
    let fresh = lib.create_node("Fresh", 0, false);
    lib.playlist_mut(fresh).unwrap().track_ids = vec![ids[0]];
    let req = ExportRequest { playlist_ids: vec![fresh], ..Default::default() };
    let report = export_to_device(&lib, &device, &req, |_, _, _| {}).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.copied, 0);
    assert_eq!(report.device_tracks, 2);
    let m = rekordcraft_core::export::device_library(&device);
    let p = m.playlists.iter().find(|p| p.name == "Fresh").unwrap();
    let rb = m.tracks.iter().find(|t| t.meta.artist == "Artist A").unwrap();
    assert_eq!(p.tracks, vec![rb.device_path.clone()]);
    assert!(rb.from_rekordbox, "the rekordbox entry stays as it was");
}

#[test]
fn same_name_and_size_with_other_contents_is_copied() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut lib, device, ids) = rekordbox_drive(tmp.path());
    // Another master of the song: same name and length, so the same size, other bytes.
    let path = lib.track(ids[0]).unwrap().path.clone();
    let before = std::fs::metadata(&path).unwrap().len();
    write_wav(&path, 4.0, 125.0);
    assert_eq!(std::fs::metadata(&path).unwrap().len(), before);
    let fresh = lib.create_node("Fresh", 0, false);
    lib.playlist_mut(fresh).unwrap().track_ids = vec![ids[0]];
    let req = ExportRequest { playlist_ids: vec![fresh], ..Default::default() };
    let report = export_to_device(&lib, &device, &req, |_, _, _| {}).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.copied, 1);
    assert_eq!(report.device_tracks, 3);
    let m = rekordcraft_core::export::device_library(&device);
    let p = m.playlists.iter().find(|p| p.name == "Fresh").unwrap();
    let rb = m.tracks.iter().find(|t| t.meta.artist == "Artist A" && t.from_rekordbox).unwrap();
    assert_ne!(p.tracks, vec![rb.device_path.clone()], "the rekordbox copy is another file");
}

#[test]
fn sync_keeps_rekordbox_items() {
    let tmp = tempfile::tempdir().unwrap();
    let (_lib, device, _) = rekordbox_drive(tmp.path());
    let empty = Library::open(&tmp.path().join("empty")).unwrap();
    // Adopt with an empty export, then plan a sync with a collection that has none of it.
    export_to_device(&empty, &device, &ExportRequest::default(), |_, _, _| {}).unwrap();
    let plan = rekordcraft_core::export::sync_plan(&empty, &device, &[]);
    assert!(plan.remove_playlists.is_empty(), "{:?}", plan.remove_playlists);
    assert!(plan.remove_tracks.is_empty(), "{:?}", plan.remove_tracks);
}

#[test]
fn remove_works_on_rekordbox_items() {
    let tmp = tempfile::tempdir().unwrap();
    let (_lib, device, _) = rekordbox_drive(tmp.path());
    let m = rekordcraft_core::export::device_library(&device);
    let t = m.tracks.iter().find(|t| t.meta.artist == "Artist A").unwrap();
    let gone = t.device_path.clone();
    let dat = device.join(t.analyze_path.trim_start_matches('/'));
    // rekordbox can keep another track's analysis in the same folder.
    let neighbour = dat.with_file_name("ANLZ0001.DAT");
    std::fs::write(&neighbour, b"other track").unwrap();
    let set = std::iter::once(gone.clone()).collect();
    let after = rekordcraft_core::export::remove_from_device(&device, &set, &[]).unwrap();
    assert_eq!(after.tracks.len(), 1);
    assert!(!device.join(gone.trim_start_matches('/')).exists());
    assert!(!dat.exists(), "the track's own analysis goes");
    assert!(neighbour.exists(), "another track's analysis in the same folder stays");
    assert_eq!(backups(&device).len(), 1);
}

#[test]
fn check_finds_analysis_at_its_analyze_path() {
    let tmp = tempfile::tempdir().unwrap();
    let (_lib, device, _) = rekordbox_drive(tmp.path());
    let mut m = rekordcraft_core::export::device_library(&device);
    // Put one track's analysis where rekordbox would, and point the track there.
    let t = &mut m.tracks[0];
    let from = device.join(rekordcraft_core::anlz::anlz_dir(&t.device_path));
    let to = device.join("PIONEER/USBANLZ/P999/0000ABCD");
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::rename(&from, &to).unwrap();
    // rekordbox numbers the files apart when two tracks share a folder (ANLZ0001.*).
    for ext in ["DAT", "EXT"] {
        std::fs::rename(to.join(format!("ANLZ0000.{ext}")), to.join(format!("ANLZ0001.{ext}"))).unwrap();
    }
    t.analyze_path = "/PIONEER/USBANLZ/P999/0000ABCD/ANLZ0001.DAT".into();
    let c = rekordcraft_core::export::check_device(&device, &m);
    assert!(c.ok(), "{:?}", c.problems);
}

#[test]
fn new_track_in_a_rekordbox_analysis_folder_takes_the_next_number() {
    use rekordcraft_core::anlz::anlz_dir;
    let tmp = tempfile::tempdir().unwrap();
    let (mut lib, device, _) = rekordbox_drive(tmp.path());
    let m = rekordcraft_core::export::device_library(&device);
    let rb = &m.tracks[0];
    let rb_dat = device.join(rb.analyze_path.trim_start_matches('/'));
    let before = std::fs::read(&rb_dat).unwrap();
    // A file name whose analysis folder is the rekordbox track's (the folder hash collides).
    let target = anlz_dir(&rb.device_path);
    let name = (0u32..)
        .map(|n| format!("X{n}.wav"))
        .find(|n| anlz_dir(&format!("/Contents/UnknownArtist/UnknownAlbum/{n}")) == target)
        .unwrap();
    let extra = tmp.path().join("extra");
    std::fs::create_dir_all(&extra).unwrap();
    write_wav(&extra.join(&name), 4.0, 130.0);
    let new_ids = lib.import_paths(&[extra]);
    let report = export_to_device(&lib, &device, &ExportRequest { track_ids: new_ids, ..Default::default() }, |_, _, _| {}).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(report.check.ok(), "{:?}", report.check.problems);
    assert_eq!(std::fs::read(&rb_dat).unwrap(), before, "rekordbox's analysis is not overwritten");
    let m = rekordcraft_core::export::device_library(&device);
    let new = m.tracks.iter().find(|t| t.device_path.ends_with(&name)).unwrap();
    assert_eq!(new.analyze_path, format!("/{target}/ANLZ0001.DAT"));
    assert!(device.join(&target).join("ANLZ0001.EXT").exists());
}

#[test]
fn broken_manifest_blocks_device_writes() {
    use rekordcraft_core::export::{remove_from_device, sync_device, SyncPlan, OLD_MANIFEST};
    let tmp = tempfile::tempdir().unwrap();
    let (lib, dev, _) = rekordbox_drive(tmp.path());
    let before = pdb_of(&dev);
    for name in [OLD_MANIFEST, "PIONEER/rekordcraft.json"] {
        let path = dev.join(name);
        std::fs::write(&path, b"{").unwrap();
        assert!(export_to_device(&lib, &dev, &ExportRequest::default(), |_, _, _| {}).is_err());
        assert!(sync_device(&lib, &dev, &SyncPlan::default(), false, |_, _, _| {}).is_err());
        assert!(remove_from_device(&dev, &Default::default(), &[]).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"{");
        assert_eq!(pdb_of(&dev), before);
    }
}

#[test]
fn sync_protects_same_named_rekordbox_playlist() {
    use rekordcraft_core::export::{device_library, sync_device, sync_plan};
    let tmp = tempfile::tempdir().unwrap();
    let (mut lib, dev, _) = rekordbox_drive(tmp.path());
    let before = device_library(&dev).playlists.remove(0);
    let id = lib.playlists.iter().find(|p| p.name == "Warmup").unwrap().id;
    lib.playlist_mut(id).unwrap().track_ids.clear();
    let plan = sync_plan(&lib, &dev, &[]);
    assert!(!plan.playlist_ids.contains(&id));
    let explicit = sync_plan(&lib, &dev, &[id]);
    assert!(!explicit.playlist_ids.contains(&id));
    sync_device(&lib, &dev, &plan, false, |_, _, _| {}).unwrap();
    let req = ExportRequest { playlist_ids: vec![id], ..Default::default() };
    assert!(export_to_device(&lib, &dev, &req, |_, _, _| {}).is_err());
    let after = device_library(&dev).playlists.remove(0);
    assert!(after.from_rekordbox);
    assert_eq!(after.tracks, before.tracks);
}

#[test]
fn failed_device_write_keeps_audio_and_analysis() {
    use rekordcraft_core::export::{device_library, remove_from_device, sync_device, SyncPlan};
    let tmp = tempfile::tempdir().unwrap();
    let (lib, dev, _) = rekordbox_drive(tmp.path());
    let t = device_library(&dev).tracks.remove(0);
    let dat = dev.join(t.analyze_path.trim_start_matches('/'));
    let audio = std::fs::read(&t.source).unwrap();
    let analysis = std::fs::read(&dat).unwrap();
    let before = pdb_of(&dev);
    // Block the temporary file for the first database write.
    std::fs::create_dir(dev.join("PIONEER/rekordbox/export.pdb.tmp")).unwrap();
    let plan = SyncPlan { remove_tracks: vec![t.device_path.clone()], ..Default::default() };
    assert!(sync_device(&lib, &dev, &plan, false, |_, _, _| {}).is_err());
    assert_eq!(std::fs::read(&t.source).unwrap(), audio);
    assert_eq!(std::fs::read(&dat).unwrap(), analysis);
    assert!(remove_from_device(&dev, &[t.device_path].into(), &[]).is_err());
    assert_eq!(std::fs::read(&t.source).unwrap(), audio);
    assert_eq!(std::fs::read(&dat).unwrap(), analysis);
    assert_eq!(pdb_of(&dev), before);
}

/// A `PCPT` entry read by rekordcrate.
fn rekordcraft_core_test_cue(bytes: &[u8]) -> rekordcrate::anlz::Cue {
    rekordcrate::anlz::Cue::read(&mut Cursor::new(bytes)).unwrap()
}

#[test]
fn drive_preferences_survive_export_and_stay_local() {
    use rekordcraft_core::device_settings::DeviceSettings;
    use rekordcraft_core::export::PlayerSettings;
    let tmp = tempfile::tempdir().unwrap();
    let lib = Library::open(&tmp.path().join("lib")).unwrap();
    let device = tmp.path().join("drive");
    let req = ExportRequest {
        player_settings: Some(PlayerSettings {
            waveform_color: 0, waveform_left: true, key_alphanumeric: true, divisions_phrase: false,
        }),
        ..Default::default()
    };
    export_to_device(&lib, &device, &req, |_, _, _| {}).unwrap();
    let mut s = DeviceSettings::load(&device, None).unwrap();
    assert_eq!(s.value(0, 10), 1);
    s.set(0, 10, 4);
    s.menu.categories.push(1);
    s.menu.sorts.swap(2, 3);
    s.menu.column = Some(21);
    s.menu.colors[2] = "Янтарный".into();
    s.menu.name = "Test".into();
    s.save(&device).unwrap();
    read_rows(&pdb_of(&device));
    export_to_device(&lib, &device, &req, |_, _, _| {}).unwrap();
    read_rows(&pdb_of(&device));
    assert_eq!(DeviceSettings::load(&device, None).unwrap(), s);
    let db = rekordcraft_core::onelib::open(&device.join("PIONEER/rekordbox/exportLibrary.db")).unwrap();
    let column: u16 = db.query_row("SELECT menuItem_id FROM sort WHERE isSelectedAsSubColumn=1", [], |row| row.get(0)).unwrap();
    assert_eq!(column, 21);
    let other = tmp.path().join("other");
    export_to_device(&lib, &other, &req, |_, _, _| {}).unwrap();
    assert_eq!(DeviceSettings::load(&other, None).unwrap().value(0, 10), 1);
}

#[test]
fn saving_settings_does_not_adopt_or_hide_a_rekordbox_library() {
    use rekordcraft_core::device_settings::DeviceSettings;
    use rekordcraft_core::export::device_library;
    let tmp = tempfile::tempdir().unwrap();
    let (lib, device, _) = rekordbox_drive(tmp.path());
    let before = device_library(&device);
    let mut settings = DeviceSettings::load(&device, None).unwrap();
    settings.menu.name = "Deck".into();
    settings.menu.colors[3] = "Gold".into();
    settings.save(&device).unwrap();
    let edited = device_library(&device);
    assert!(edited.settings_only);
    assert!(!edited.tracks.is_empty());
    assert_eq!(edited.tracks.len(), before.tracks.len());
    assert_eq!(edited.playlists.len(), before.playlists.len());
    let pdb = pdb_of(&device);
    read_rows(&pdb);
    export_to_device(&lib, &device, &ExportRequest::default(), |_, _, _| {}).unwrap();
    assert!(!device_library(&device).settings_only);
    assert_eq!(std::fs::read(backups(&device)[0].join("export.pdb")).unwrap(), pdb);
}

#[test]
fn unknown_settings_file_does_not_stop_the_export() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = Library::open(&tmp.path().join("lib")).unwrap();
    let device = tmp.path().join("drive");
    std::fs::create_dir_all(device.join("PIONEER")).unwrap();
    // A shorter file than the ones we know, as another program might leave.
    let odd = vec![7u8; 40];
    std::fs::write(device.join("PIONEER/DEVSETTING.DAT"), &odd).unwrap();
    let report = export_to_device(&lib, &device, &ExportRequest::default(), |_, _, _| {}).unwrap();
    assert!(report.errors.iter().any(|e| e.contains("Device settings")));
    assert_eq!(std::fs::read(device.join("PIONEER/DEVSETTING.DAT")).unwrap(), odd);
    read_rows(&pdb_of(&device));
}

#[test]
fn dj_defaults_apply_only_on_first_export() {
    use rekordcraft_core::device_settings::DeviceSettings;
    let tmp = tempfile::tempdir().unwrap();
    let lib = Library::open(&tmp.path().join("lib")).unwrap();
    let device = tmp.path().join("drive");
    let mut template = DeviceSettings::factory();
    template.menu.categories.swap(0, 1);
    template.menu.sorts.swap(2, 3);
    template.menu.column = Some(21);
    template.set(2, 25, 0x80);
    let req = ExportRequest { device_template: Some(template.clone()), ..Default::default() };
    export_to_device(&lib, &device, &req, |_, _, _| {}).unwrap();
    let saved = DeviceSettings::load(&device, None).unwrap();
    assert_eq!(saved.menu.categories, template.menu.categories);
    assert_eq!(saved.menu.sorts, template.menu.sorts);
    assert_eq!(saved.menu.column, Some(21));
    assert_eq!(saved.value(2, 25), 0x80);
    template.menu.column = None;
    template.set(2, 25, 0x81);
    let other = ExportRequest { device_template: Some(template), ..Default::default() };
    export_to_device(&lib, &device, &other, |_, _, _| {}).unwrap();
    let reloaded = DeviceSettings::load(&device, None).unwrap();
    assert_eq!(reloaded.menu, saved.menu);
    assert_eq!(reloaded.value(2, 25), 0x80);
}
