# Stage 04 — Apple Music — RESULT

## What was done

- `crates/core/src/applemusic.rs`: the Music library as plain data (`AmLibrary`,
  `AmTrack`, `AmPlaylist`), `build()` that filters the framework's rows, and the collection
  side: `Library::add_apple_music_tracks` and `Library::import_apple_music` (mirror under an
  `Apple Music` folder; a second import updates the same node).
- `crates/core/src/applemusic/itl.rs`: `read()` through `objc2-itunes-library` (macOS);
  other platforms get a `read()` that returns an error.
- `crates/core/src/applemusic/edit.rs`: `Edit` (Append, AddFiles, RemoveAt, Rewrite) run
  through `osascript`, values passed as arguments, each call with a 120 s limit; the
  playlist is read back after every edit.
- App: `Section::AppleMusic` is back on the strip (macOS only) with a note icon and a
  Preferences › View › Layout toggle; `View::AppleMusic(Option<pid>)`; the new
  `crates/app/src/applemusic.rs` draws the tree and the track list and runs the actions;
  drives, collection playlists and All Tracks accept dragged Music tracks and playlists.
- `scripts/bundle-macos.sh`: `NSAppleMusicUsageDescription` and
  `NSAppleEventsUsageDescription`.
- `docs/FEATURES.md`, and stages 02–04 added to the stage list in `docs/PRD.md`.

## Deviations from the TRD and why

- `import_apple_music` lives in `applemusic.rs` (an `impl Library` block, as `rbxml.rs`
  does for its import), not in `library.rs`: the code stays next to the types it reads.
- **Edits that could lose tracks in Music are refused.** Found in code review:
  - `RemoveAt` carries the pid expected at each position; the script checks them all
    before deleting anything, so a playlist changed in Music.app since it was read is not
    touched ("the playlist changed in Music; refresh and try again");
  - `Rewrite` first reads Music's list and refuses when the new order does not hold
    exactly the same tracks;
  - the app refuses a reorder while a track of the playlist has no file (Music would not
    take it back after clearing the list);
  - a playlist that holds streaming/cloud/DRM items (`AmPlaylist::hidden > 0`) is read
    only: its row positions would not match Music's.
- The PRD's "drag onto Collection" is done as a drop on Playlists › All Tracks and on
  collection playlists; the Collection section's own tree does not take Music drops.
- Dropping rows of a playlist on that same playlist's tree row does nothing (it would add
  copies).

## How it was checked

- Unit tests (TDD): core `applemusic` 13 (filtering, folders, editability, collection add
  and import, script arguments, remove pids, reorder check, error texts), app 3 (`reorder`,
  strip on macOS only, saved `AppleMusic` section). All workspace tests pass; clippy has no
  new warnings.
- Ignored tests run on the owner's Mac (`cargo test -p rekordcraft-core --lib applemusic
  -- --ignored`): reading the real library (1169 tracks, 120 playlists, 0.2 s), and
  append / reorder / stale remove refused / remove / add file / lossy rewrite refused on a
  temporary playlist `rekordcraft-test`, deleted afterwards.
- By hand before coding (AppleScript): `move` does nothing on Music 1.7.2; `duplicate`
  fails for a track whose file is missing; `add` of a file already in Music reuses it.
- Coverage was not measured (`cargo-llvm-cov` is not installed); every new core function
  except the objc2/osascript layer has a unit test, and that layer has the ignored tests.

## Known issues and debt

- The UI was not clicked through by hand yet: tree, list, drag and drop, the media
  library and Automation prompts of the bundled app.
- Windows: not compiled locally (no Windows target installed); CI builds it on main.
- A track's file under Desktop/Downloads may show as missing until macOS gives the app
  access to those folders.
- On the owner's library 581 of 1169 tracks point to files that no longer exist; they are
  grey and cannot be used until relinked in Music.
- A reorder of a long playlist re-adds every track (Music has no working `move`); it runs
  on a thread but can take seconds, and it resets Music's "date added to playlist".
- Loading a Music track into a deck adds it to the collection first.

## What the next stage must know

- Music is addressed only by persistent ID (16 upper-case hex); positions are trusted only
  after the pid check in the script.
- `AmLibrary` is read once per Refresh; after an edit only that playlist is replaced with
  the list read back from Music.
