# Stage 04 — Apple Music — TRD

How the [PRD](PRD.md) is built. Reading and writing Music's library are macOS-only
(`#[cfg(target_os = "macos")]`); on Windows the section is not in the strip.

## What was checked on the owner's Mac before writing this (macOS 27.2, Music 1.7.2)

- `ITLibrary` (iTunesLibrary.framework) reads the library from a plain binary: 1169 tracks,
  128 playlists with folders (`parentID`), in about a second. No prompt came up for the
  terminal; a bundled app may get the media library prompt.
- AppleScript (`osascript`) controls Music after the "control Music" prompt:
  - `duplicate <track> to <user playlist>` appends a track. **It fails (-10006) when the
    track's file is missing**; it works when the file is there;
  - `add (POSIX file "<path>") to <playlist>` adds a file; a file already in the library
    is reused (same persistent ID, no duplicate entry);
  - `delete track i of <playlist>` removes it from the playlist only; the library keeps it;
  - **`move` does nothing** (no error, order unchanged). Reordering is done by clearing the
    playlist and appending the tracks again in the new order (3 tracks: well under 1 s);
  - a playlist is found by `first user playlist whose persistent ID is "<16 hex>"`, a track
    by `first track of library playlist 1 whose persistent ID is "<16 hex>"`. ITLibrary's
    `persistentID` printed as `%016X` is the same value.
- In ITLibrary, Music's own lists have `distinguishedKind != none` ("Music", "Movies",
  …); "Library" is the master playlist (`isMaster`). Folders have `kind = folder`, smart
  lists `kind = smart`.

## Modules

### `crates/core/src/applemusic.rs` (new; data types build on every platform, reading only on macOS)

```rust
pub struct AmTrack {
    pub pid: String,          // persistent ID, 16 upper-case hex digits
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub bpm: f32,
    pub duration_s: f32,
    pub available: bool,      // the file exists now
}

pub enum AmKind { Playlist, Smart, Folder }

pub struct AmPlaylist {
    pub pid: String,
    pub parent: Option<String>,
    pub name: String,
    pub kind: AmKind,
    pub tracks: Vec<String>,  // track pids, in Music's order
}

pub struct AmLibrary {
    pub tracks: HashMap<String, AmTrack>,
    pub playlists: Vec<AmPlaylist>, // Music's order; no master, no distinguished lists
    pub all: Vec<String>,           // "All Tracks": the master list's order
    pub skipped: usize,             // items with no local file (stream, cloud, DRM)
}

impl AmPlaylist { pub fn editable(&self) -> bool } // kind == Playlist

/// One media item / playlist as ITLibrary gives it, before filtering.
pub struct RawItem { pid, location: Option<PathBuf>, cloud: bool, drm: bool, title, artist, album, genre, bpm, duration_s }
pub struct RawPlaylist { pid, parent, name, kind, distinguished: bool, master: bool, items: Vec<String> }

/// Filters and shapes the raw rows: drops items without a local file, distinguished
/// lists and the master (its items become `all`), drops playlist entries whose track was
/// dropped, sets `available` with `Path::exists`.
pub fn build(items: Vec<RawItem>, playlists: Vec<RawPlaylist>) -> AmLibrary;

#[cfg(target_os = "macos")]
pub fn read() -> Result<AmLibrary>; // ITLibrary → RawItem/RawPlaylist → build
```

`read` is a thin layer over `objc2-itunes-library` (new macOS-only dependency of core, same
`objc2` 0.6 family already in `Cargo.lock`). An `ITLibrary` init error (no access) becomes
`Err` with a text that names the privacy setting.

### `crates/core/src/applemusic/edit.rs` — writing through `osascript` (macOS only)

Each function runs one AppleScript with `osascript -` (script on stdin, values as `argv`,
never pasted into the script text, so names and paths with quotes are safe):

```rust
pub fn append(playlist: &str, tracks: &[String]) -> Result<()>;     // duplicate by pid
pub fn add_files(playlist: &str, paths: &[PathBuf]) -> Result<Vec<String>>; // add POSIX file; returns pids
pub fn remove_at(playlist: &str, indices: &[usize]) -> Result<()>;  // 0-based; deleted high → low
pub fn rewrite(playlist: &str, tracks: &[String]) -> Result<()>;    // reorder
pub fn tracks(playlist: &str) -> Result<Vec<String>>;               // read back
```

`rewrite` reads the old list first; if a step fails it tries to put the old list back,
then returns the error. `osascript` exit code ≠ 0 → `Err` with its stderr. A missing
"control Music" permission is error -1743; it maps to a text that names the setting.

Why `osascript` and not ScriptingBridge/NSAppleScript through objc2: no extra code to
bind, the same scripts were tested by hand, and a process boundary keeps an AppleScript
hang away from the UI thread (each call has a timeout).

### `crates/core/src/library.rs`

```rust
/// Name of the collection folder Music playlists are imported into.
pub const APPLE_MUSIC_FOLDER: &str = "Apple Music";

pub struct AmImport { pub playlists: Vec<u32>, pub added: Vec<u32>, pub skipped: usize }

/// Adds the playlists' available tracks (`import_paths`, so a file already here is reused)
/// and mirrors them under the "Apple Music" folder: a Music folder becomes a collection
/// folder, a playlist a playlist. A node with the same name under the same parent is
/// reused and its track list replaced, so a second import does not duplicate.
pub fn import_apple_music(&mut self, am: &AmLibrary, root_pid: &str) -> AmImport;
```

### App (`crates/app`)

- `jobs.rs`: `Msg::AppleMusicLoaded(Result<AmLibrary, String>)` and
  `Msg::AppleMusicEdited { playlist: String, result: Result<Vec<String>, String> }` (the
  playlist's tracks read back after the edit). `Jobs::apple_music_read()` and
  `Jobs::apple_music_edit(op)` run on a thread, as export does.
- `main.rs`: `View::AppleMusic(Option<String>)` (`None` = All Tracks; not saved in prefs,
  like `View::Device`). `App.apple_music: Option<AmLibrary>`, plus a loading/error state.
- `sidebar.rs`: `Section::AppleMusic` goes back to `Section::ALL` on macOS only (the variant
  never left the enum, so old prefs load). It gets an icon (a note). Body: "Refresh", "All
  Tracks", then the playlist tree. Context menu: Import Playlist, Export to <drive>.
  A Music playlist row accepts a drop of `DragTracks` (collection) and of a new
  `DragAmTracks(Vec<String>)` (Music tracks) when `editable()`.
- `applemusic.rs` (new, app): the track table of the chosen node, drawn like `device.rs`
  (egui_extras table, multi-select, grey rows for `!available`). Actions: Add to
  Collection, Remove from Playlist (Delete key), drag rows to reorder (editable lists only),
  double-click = add + `load_into_deck`. Dragging rows out carries `DragAmTracks`; a drop
  on Collection, a collection playlist or a drive adds them first.
- Export to drive: `import_apple_music` for that playlist, then the existing
  `export_to(device, ExportRequest { playlist_ids, .. })`.
- After an edit: the cached `AmPlaylist.tracks` is set to the list read back from Music, so
  the view shows Music's real state; no full re-read.
- `scripts/bundle-macos.sh`: `NSAppleMusicUsageDescription` and
  `NSAppleEventsUsageDescription` in `Info.plist`.

## Data flow

```
ITLibrary ──read()──▶ AmLibrary (in App, read once / Refresh)
                         │ view, select
     ┌───────────────────┼──────────────────────────┐
 Add / Import / Export   │                    Edit a Music playlist
 import_apple_music ─▶ Library ─▶ export     edit::* (osascript) ─▶ Music.app
                                              tracks() read back ─▶ AmLibrary cache
```

## Error handling

- No media library access → section text with the System Settings path; Refresh retries.
- No "control Music" permission (-1743), Music busy, timeout → status bar message; the
  playlist is read back so the view matches Music.
- Missing files are skipped before any call; the status bar gives the count.
- `rewrite` restores the old order on failure (best effort; the error says if the restore
  also failed).

## Tests (TDD)

- core `applemusic::build`: drops items without location / cloud / DRM and counts them;
  hides master and distinguished lists; keeps folder nesting; drops playlist entries of
  dropped tracks; `available` false for a missing file; `editable` only for plain
  playlists.
- core `import_apple_music`: new tracks added, existing file not duplicated, folder nesting
  mirrored under "Apple Music", second import replaces the list (one copy), missing files
  skipped and counted.
- core `edit`: the AppleScript argument building (pids, 1-based indices high → low) is a
  pure function and is tested; the `osascript` call itself is not run in CI.
- `#[ignore]` tests for the real thing on the owner's Mac: `read()` returns tracks; the
  edit functions on a temporary playlist `rekordcraft-test`, which is deleted at the end.
- app: `Section::ALL` contains AppleMusic on macOS only; prefs with
  `sidebar_section = "AppleMusic"` load and open it on macOS.
- Coverage ≥ 70% for the new core code; the objc2 and osascript layers are checked by
  the ignored tests and by hand.

## Risks

- Many tracks in Music may point to missing files (on the owner's library: 581 of 1169).
  They are shown grey and skipped, never sent to Music (that call fails).
- macOS privacy: files in Desktop/Downloads may need the app to have access to those
  folders; the first access prompts. Without it, such tracks show as missing.
- ITLibrary's data can lag Music by a few seconds after an edit; that is why the view uses
  the list read back through AppleScript, not a re-read through ITLibrary.
- `rewrite` on a long playlist (hundreds of tracks) can take seconds; it runs on a thread
  and the list shows it is busy.
- Apple may change Music's scripting (as `move` already does nothing): the ignored test
  on a temporary playlist catches that.
