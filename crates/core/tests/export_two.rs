//! Two drives written at the same time, and an export that is stopped.

use rekordcraft_core::export::{device_library, export_to_device, sync_device, sync_plan, ExportRequest};
use rekordcraft_core::library::{Library, Track};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};

/// Tracks that are not analysed yet: every export has to analyse and store them.
fn library(dir: &Path, n: usize) -> (Library, Vec<u32>, u32) {
    let mut lib = Library::open(&dir.join("lib")).unwrap();
    let ids: Vec<u32> = (0..n)
        .map(|k| {
            let path = dir.join(format!("Song {k}.wav"));
            let data: Vec<u8> = (0..44_100 * 4u32).flat_map(|i| (((i * (k as u32 + 3)) % 8000) as i16 - 4000).to_le_bytes()).collect();
            let mut f = b"RIFF".to_vec();
            f.extend((36 + data.len() as u32).to_le_bytes());
            f.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
            f.extend(44_100u32.to_le_bytes());
            f.extend(88_200u32.to_le_bytes());
            f.extend(b"\x02\0\x10\0data");
            f.extend((data.len() as u32).to_le_bytes());
            f.extend(data);
            std::fs::write(&path, f).unwrap();
            lib.add_track(Track { path, title: format!("Song {k}"), ..Default::default() })
        })
        .collect();
    let list = lib.create_playlist("Set");
    lib.playlist_mut(list).unwrap().track_ids = ids.clone();
    (lib, ids, list)
}

#[test]
fn two_drives_are_written_at_the_same_time() {
    let tmp = tempfile::tempdir().unwrap();
    let (lib, ids, list) = library(tmp.path(), 4);
    // Both are inside the export at once: each waits there for the other.
    let meet = Barrier::new(2);
    std::thread::scope(|s| {
        for name in ["A", "B"] {
            let (lib, meet, root) = (&lib, &meet, tmp.path().join(name));
            s.spawn(move || {
                let req = ExportRequest { playlist_ids: vec![list], ..Default::default() };
                let r = export_to_device(lib, &root, &req, |done, _, _| {
                    if done == 1 {
                        meet.wait();
                    }
                })
                .unwrap();
                assert!(r.check.ok() && r.errors.is_empty() && r.exported == 4, "{r:?}");
            });
        }
    });
    for id in ids {
        assert!(lib.load_analysis(id).is_some());
    }
    let left: Vec<_> = std::fs::read_dir(lib.root().join("analysis")).unwrap().map(|e| e.unwrap().file_name()).filter(|n| n.to_string_lossy().ends_with(".tmp")).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_stopped_export_leaves_the_playlists_and_a_whole_drive() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut lib, ids, list) = library(tmp.path(), 4);
    let usb = tmp.path().join("USB");
    lib.playlist_mut(list).unwrap().track_ids = ids[..1].to_vec();
    let req = ExportRequest { playlist_ids: vec![list], ..Default::default() };
    export_to_device(&lib, &usb, &req, |_, _, _| {}).unwrap();

    // Three more, stopped during the second.
    lib.playlist_mut(list).unwrap().track_ids = ids[1..].to_vec();
    let stop = Arc::new(AtomicBool::new(false));
    let at = |n: usize| {
        let stop = stop.clone();
        move |done: usize, _: usize, _: &str| {
            if done == n {
                stop.store(true, Ordering::Relaxed)
            }
        }
    };
    let r = export_to_device(&lib, &usb, &ExportRequest { cancel: Some(stop.clone()), ..req }, at(1)).unwrap();
    assert!(r.cancelled && r.check.ok() && r.errors.is_empty(), "{r:?}");
    let m = device_library(&usb);
    assert_eq!((r.exported, m.tracks.len(), m.playlists.len(), m.playlists[0].tracks.len()), (2, 3, 1, 1));

    // A stopped sync removes nothing, though the first song is in no list any more.
    stop.store(false, Ordering::Relaxed);
    let mut plan = sync_plan(&lib, &usb, &[]);
    assert_eq!(plan.remove_tracks.len(), 1);
    plan.cancel = Some(stop.clone());
    let r = sync_device(&lib, &usb, &plan, false, at(0)).unwrap();
    assert!(r.cancelled);
    assert_eq!(device_library(&usb).tracks.len(), 3);
    assert!(usb.join(m.playlists[0].tracks[0].trim_start_matches('/')).is_file());
    // Not stopped, it finishes the work.
    plan.cancel = None;
    assert!(!sync_device(&lib, &usb, &plan, false, |_, _, _| {}).unwrap().cancelled);
    let m = device_library(&usb);
    assert_eq!((m.tracks.len(), m.playlists[0].tracks.len()), (3, 3));
}
