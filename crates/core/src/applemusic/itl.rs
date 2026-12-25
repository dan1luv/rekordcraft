//! Reading the library through iTunesLibrary.framework.

use anyhow::{anyhow, Result};
use objc2::rc::Retained;
use objc2_foundation::{NSNumber, NSString};
use objc2_itunes_library::{ITLibDistinguishedPlaylistKind, ITLibMediaItem, ITLibPlaylist, ITLibPlaylistKind, ITLibrary};

use super::{build, AmKind, AmLibrary, RawItem, RawPlaylist};

/// Read the current user's Music library. Fails when the app has no access to it
/// (System Settings › Privacy & Security › Media & Apple Music).
pub fn read() -> Result<AmLibrary> {
    let version = NSString::from_str("1.0");
    // SAFETY: plain framework calls on objects it returns; nothing is shared across threads.
    let lib = unsafe { ITLibrary::libraryWithAPIVersion_error(&version) }.map_err(|e| {
        anyhow!(
            "Could not read the Music library ({}). Allow rekordcraft in System Settings › Privacy & Security › Media & Apple Music.",
            e.localizedDescription()
        )
    })?;
    let items: Vec<RawItem> = unsafe { lib.allMediaItems() }.iter().map(|i| raw_item(&i)).collect();
    let playlists: Vec<RawPlaylist> = unsafe { lib.allPlaylists() }.iter().map(|p| raw_playlist(&p)).collect();
    let am = build(items, playlists);
    Ok(am)
}

/// A persistent ID as AppleScript shows it: 16 upper-case hex digits.
fn pid(n: &NSNumber) -> String {
    format!("{:016X}", n.as_u64())
}

fn text(s: Option<Retained<NSString>>) -> String {
    s.map(|s| s.to_string()).unwrap_or_default()
}

fn raw_item(i: &ITLibMediaItem) -> RawItem {
    unsafe {
        let location = i.location().and_then(|u| u.path()).map(|p| p.to_string().into());
        let artist = i.artist().and_then(|a| a.name());
        let album = i.album().title();
        let id = i.persistentID();
        RawItem {
            pid: pid(&id),
            location,
            cloud: i.isCloud(),
            drm: i.isDRMProtected(),
            title: i.title().to_string(),
            artist: text(artist),
            album: text(album),
            genre: i.genre().to_string(),
            grouping: text(i.grouping()),
            bpm: i.beatsPerMinute() as f32,
            duration_s: i.totalTime() as f32 / 1000.0,
        }
    }
}

fn raw_playlist(p: &ITLibPlaylist) -> RawPlaylist {
    unsafe {
        let kind = match p.kind() {
            ITLibPlaylistKind::Folder => AmKind::Folder,
            ITLibPlaylistKind::Regular => AmKind::Playlist,
            _ => AmKind::Smart,
        };
        let id = p.persistentID();
        let parent = p.parentID().map(|n| pid(&n));
        let items = p.items().iter().map(|i| pid(&i.persistentID())).collect();
        RawPlaylist {
            pid: pid(&id),
            parent,
            name: p.name().to_string(),
            kind,
            distinguished: p.distinguishedKind() != ITLibDistinguishedPlaylistKind::KindNone || !p.isVisible(),
            master: p.isPrimary(),
            items,
        }
    }
}

#[cfg(test)]
mod tests {
    /// Reads the real library of the user running the tests: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn reads_the_real_music_library() {
        let am = super::read().unwrap();
        eprintln!("tracks {}, playlists {}, skipped {}", am.tracks.len(), am.playlists.len(), am.skipped);
        assert!(!am.all.is_empty());
        assert!(am.all.iter().all(|t| am.tracks.contains_key(t)));
        assert!(am.tracks.values().all(|t| t.pid.len() == 16));
    }
}
