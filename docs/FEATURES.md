# Features (0.11.0)

Everything rekordcraft does, in detail. Back to the [README](../README.md).


- **Collection:**
  - import files and folders (button, drag and drop, or command-line arguments);
  - formats: mp3, m4a/aac, flac, wav and aiff;
  - tags and embedded artwork are read with `lofty`;
  - **rekordbox collection import** (the "⇩ rekordbox xml" button, or drop the file on the window): in rekordbox choose File → Export Collection in xml format. Tracks come over with their tags, key, rating, colour, hot cues, memory cues, loops and beat grid (tempo changes included), and the playlist tree goes into a `rekordbox` folder. Tracks already in rekordcraft (same file) take rekordbox's data; importing again replaces the folder. Files not found on this computer are counted and skipped.
  - **rekordbox's library, shown as in rekordbox** (Preferences › Advanced › rekordbox library, on by default): rekordbox 6/7's own library on this computer (`master.db`, found through rekordbox's settings and opened with the key rekordbox keeps in them, read from a copy so rekordbox may stay open) is read at start and again whenever rekordbox changes it, with no import step. Its tracks come in or are updated with their tags, key, rating, colour, Date Added, hot and memory cues and loops with their names, and beat grids from rekordbox's analysis files (a track's analysis is rewritten only when rekordbox's grid changed). Its playlist tree sits at the top of the tree in rekordbox's order, with no import folder; each playlist follows rekordbox's (renamed, moved, emptied or deleted there, the same here), and playlists made in rekordcraft stay after them. The folder an earlier XML import made is replaced. Intelligent playlists are left out and counted. File › Import › Read rekordbox Library Now (or the row in the rekordbox xml section) reads it at once.
  - **One library with rekordbox** (same card, "Save changes to rekordbox's library", on by default), as rbxport works with rekordbox's library: ratings, colours, comments, cues, beat grids and the playlist tree edited here (playlists and folders made, renamed, moved, deleted; tracks added, removed, reordered) are written into rekordbox's `master.db` while neither rekordbox nor its agent runs, in one transaction, with rekordbox's own bookkeeping (change counter, `rb_local_usn`, soft deletes). The first write of a session copies rekordbox's library aside (`backups/rekordbox` in the app's data folder, the last five kept). rekordcraft remembers what the two libraries last agreed on: an item changed only here is written there, one changed only in rekordbox is taken from it, and when both changed it rekordbox's wins. Cues go too (hot cues, memory cues, loops, their names, the Active Loop): unchanged ones keep their rows and colours in rekordbox, new ones are written as rekordbox writes them. So do beat grids edited here: the track's analysis file in rekordbox's share folder gets the new grid (copied aside first, to `backups/rekordbox/anlz`) and its row the BPM. Playlists made here go to rekordbox with those of their tracks rekordbox has; intelligent playlists and tags are not written yet. The tree shows playlists in list order (rekordbox's), folders and playlists mixed.
  - **Editing a track**: with a track selected, one click on one of its cells (title, artist, album, genre, label, remixer, comments, year, key, BPM) opens the cell for typing, as in rekordbox (at once; a second click right after makes it a double-click, which drops the edit and loads the track). A BPM typed there puts the whole beat grid at that tempo from its first beat, as rekordbox does (40–300 BPM; not on a locked grid); Enter or a click elsewhere keeps it, Escape drops it. A double-click still loads the track. Track Information (right-click › Show Information, ℹ at the right edge, or Edit… in the deck's INFO tab) edits every field and shows the track's My Tags by category, a click putting one on or off; the INFO tab lists the loaded track's My Tags.
  - **Auto Cue** (Preferences › Controller › Auto Cue), as rekordbox's: a loaded track is cued at the start of the track with Auto Cue off, at the first memory cue with the level at MEMORY, or where the sound first gets louder than the level (−36 … −78 dB, read from the 3-band waveform) — per deck. Until set here it follows rekordbox's own setting (`rekordbox3.settings`), else on at −60 dB.
  - **rekordbox's browse settings** (same card, on by default): at start rekordcraft takes rekordbox's track list layout from its `browseSetting.xml`: the visible columns in rekordbox's order with their widths, the sort (column and direction) and the tree's width. A layout is taken again only when rekordbox's changed, so columns changed in rekordcraft stay otherwise.
  - **Apple Music** (macOS, the ♪ section of the strip): Music.app's playlists and folders, read through Apple's iTunesLibrary framework (macOS asks once for access to the media library), with All Tracks. A node's tracks show in the list; tracks whose file is missing are grey, and streaming / cloud / DRM items are not listed. "Add to Collection", "Load to Deck" and "Export to <drive>" on tracks; "Import to Collection" (into an `Apple Music` folder, mirroring Music's folders; importing again updates the same playlist) and "Export to <drive>" on playlists; Music tracks and playlists can also be dragged onto collection playlists, All Tracks and drives. **Editing Music's playlists**: drop Music or collection tracks on a plain Music playlist to add them, Delete / "Remove from Playlist" to take tracks out (they stay in the Music library), drag rows to reorder. Changes go to Music.app through AppleScript (macOS asks once to let rekordcraft control Music) and the list then shows Music's playlist as read back. Smart playlists, folders and playlists holding streaming items are read only; a reorder is refused while a track of the playlist has no file, and an edit is refused when the playlist changed in Music since it was read.
- **Analysis**, run in the background on all cores:
  - duration, tempo and beat grid (`beat.rs`):
    - tempo from the autocorrelation of a spectral-flux onset curve, summed over 1, 2, 4 and 8 beats so that ¾ and ⅔ tempos lose, in the DJ range 88–176 BPM, then refined to 0.01 BPM over the whole track and rounded to a whole BPM when that fits as well;
    - beats on the attack: the comb is placed on the kick band and the whole spectrum, then on the sharpest broadband rise, and moved half a beat when the kick is stronger there (off-beat claps, hats or bass) or the track's first attack falls there;
    - bar starts where the arrangement (band energies) and the harmony (pitch classes) change;
    - measured on 120 tracks against rekordbox's own grids (`bench_grid` example): BPM right on 91 % (was 68 %), within 0.5 BPM on 97 %; beats within 15 ms of rekordbox's on 74 % of the tracks with the right tempo (was 19 %), bars right on 61 % (was 49 %);
  - MP3s are decoded on rekordbox's timeline: the encoder delay is kept, and a LAME info frame plays as a frame of silence (rekordbox does this; ffmpeg-made files have no such frame). Grids and cues from rekordbox now line up with the audio, and exported grids line up on the players. Analyses made before move their waveforms on load; re-analyse a track (right click → Analyze Track) or all of them (EXPORT → Re-analyze all tracks) to get the new grid. Re-analysis keeps grids that came from rekordbox and locked grids;
  - key, shown in Classic or Camelot notation: a bass and a treble chroma with drums and noise taken out (each semitone against its neighbours), scored with key weights fitted on 1192 tracks labelled by Mixed In Key. Same key as Mixed In Key on 77 % (was 26 %), same or a neighbouring Camelot key on 86 % (`bench_key` example). A key already in the tags is kept;
  - waveforms in the player formats, including the 3-band waveforms (low, mid and high) used by CDJ-3000-class players. They are computed the way rekordbox computes them (ported from rbxport's reading of rekordbox's analyser): on 1,085 tracks of a rekordbox collection 98–99.9 % of the values equal rekordbox's own (`bench_rbwave` example), the 3-band gain (`PWVC`) included. MP3s keep their encoder padding at the end, as rekordbox decodes them, so the waveforms have rekordbox's length. Analyses made before are recomputed when a track loads or is exported.
  - **phrase analysis**: the track is split on bar boundaries (4-bar steps, at least 8 bars per phrase) where the low, mid and high band energies change most. Parts are labelled Intro, Up, Down, Chorus, Outro, or Intro, Verse, Bridge, Chorus, Outro for tracks with little kick. Phrases follow grid edits, and analyses made before this are filled in when a track loads or is exported. The deck shows them as rekordbox does: named blocks under the overview and a named band along the bottom of the detail waveform, in rekordbox's colours (Intro red, Up purple, Down ochre, Chorus green, Outro blue). Export writes them as `PSSI` in `ANLZ0000.EXT`, masked the way rekordbox masks it. The detection is our own, so phrase boundaries and labels can differ from rekordbox's. Preferences › Analysis › Phrase turns phrase analysis off: no phrases are detected and none go to the drive. Preferences › View › Layout › Phrases shows or hides them on the enlarged and the full waveform.
- **Interface** laid out like rekordbox's Export mode: black theme, deck on top, browser below. The window opens maximized; text is in the system sans (Arial), and the colours are taken from rekordbox (grey #1e1e1e panels, list rows alternating #0f0f0f and #202020, selection #314b66, key match #74fa4b, a black status bar with the list's track count, length and size):
  - slim top bar: the EXPORT ▾ menu (import tracks, folder or rekordbox xml, analyze), progress and messages, the export device and button, ⚙ (key notation), the player layout menu (the current layout's picture ▾, as in rekordbox: 1 PLAYER, 2 PLAYER — rekordbox's layout: player A on top (title, times, key, BPM, BEAT SYNC / MASTER, overview, control row), one enlarged waveform with A above the centre line and B below it (shared zoom), player B at the bottom; CUE / PLAY of both and a vertical A–B crossfader on the left, each player's cue list (time, name, ×) with MEMORY / HOT CUE / INFO on the right. The control row has beat jump back / to the cue point / forward, MEMORY, AU / MA loops with the length, tempo − BPM + (− / + step 0.02 % as rekordbox's, double-click the BPM to type one in, drag it for fine steps), pitch bend while held, MT, RST (own tempo) and Q. MASTER makes a player the tempo master (the first to play becomes it); BEAT SYNC follows the master's tempo and lines up the beat. Each player has its own audio; double-clicked tracks load into the last player used ("Load to Player A/B" in the row menu, or drop a track on a player); SIMPLE PLAYER — rekordbox's low row: PLAY, artwork, the title with the overview under it, remaining / elapsed time (tenths smaller), key and BPM on the title line, and the track's rating at the right (click a star to set it); FULL BROWSER — no deck. "PLAYER A ▾" above the list picks the Traffic Light source in every layout: MASTER DECK, PLAYER A (or B in 2 PLAYER); the Key column lights green the keys that mix with that player's track), the panels menu ☰ (playlist palette, tree, My Tag, Related Tracks, artwork list, Category Filter, Track Filter, the waveform colour: BLUE, RGB or 3Band), ⓘ (the log of messages with their times), the MASTER volume knob (blue ring like rekordbox: drag up/down or scroll to turn, double-click for 0 dB; 0 dB sits at 80 % of the travel, the top goes to +6 dB, fully down mutes; it drives both the deck and the preview player, is smoothed so it never clicks, and is saved in ui.json), a master level meter after the master gain, a small audio CPU load bar and a clock;
  - left: an icon strip that jumps to Collection, Playlists, Apple Music (macOS), Histories, Explorer or Devices, hides or shows the tree («/»), and imports tracks (⊕); Tree View (All Tracks, Playlists, Histories, Explorer, Devices, with counts in a right-hand column) and Column View (Date Added by month, Genre, Artist and Album, each opening into its values); **Explorer**: the folders that hold collection tracks, each listing its tracks, with "Import N new file(s)" for audio files in it that are not in the collection yet;
  - a dense track list (18 px rows, grey column headers, cover art filling its cell) that scrolls sideways when the columns are wider than the window.
  - the four buttons left of the search box, as in rekordbox: **track list**; **artwork list** (taller rows: preview, a large cover, short info — title over artist, BPM and key — album, genre, rating, time, date added); **Category Filter** (Genre / Artist / Album columns above the list with "All (N …)"; a genre narrows the artists, an artist the albums); **Track Filter** (BPM list or the MASTER PLAYER's BPM with a ± 0–6 % range, KEY, RATING, COLOR and the four My Tag columns with AND / OR; a tick box switches each column off; RST clears all); the search box has ▾ to choose the fields it looks in and ⊗ to clear it; the button at the top of the right edge shows or hides the playlist palette;
  - the first column shows CUE on tracks with cues; the Key cell lights green for keys that mix with the deck;
  - the playlist palette: four tabs above the list; pick a tab's playlist with ⊟ (or drop a playlist from the tree on it), click to open it, drop tracks on it to add them;
  - the funnel over the list's first column opens rekordbox's attribute filter (Select All, SoundCloud … Video, LINK file, Karaoke File, Edited Tracks, No Attribute; OK / Cancel) and is blue while it hides something — local files are Video or No Attribute; the next column carries the status marks: ? file not found, ★ analysed, CUE when the track has cues, ▶ for the deck's track and ♪ for the previewed one; the Preview cell is black, with memory cues as red marks at the top; hovering an artwork cell shows a play button that previews the track from the start while the pointer stays on that artwork — it stops when the pointer leaves (on the previewing track, a skip button jumps an eighth ahead); hovering the deck's artwork shows an eject button that takes the track out of the paused player;
  - a panel strip on the right edge: My Tag panel, **Related Tracks** (⇄: tracks within ±6 % BPM, half or double counted, in a key that mixes with the deck's track, closest BPM first; double-click loads, drag adds to playlists) and Track Information.
- **Deck** (top panel):
  - left strip: previous / next track of the list, beat jump (1 beat to 32 bars), round CUE and PLAY;
  - header: artwork, title, artist, remaining and elapsed time, key, BPM, and the overview below;
  - CUE/LOOP row laid out as rekordbox's, each control at the same share of the width: hot cue pads A–H (dark boxes, set cues green with a black letter; hover a set pad and click its × to delete it), MEMORY ◀ ▶ ×, AU (auto beat loop) / MA (manual IN–OUT loop) and the loop length between ‹ ›, Q and the ☰ menu with rekordbox's items: Change waveform color (BLUE / RGB / 3Band), Analyze Track, Beat Count Display (bar.beat at the playhead, or bars / beats left to the next memory cue), Export Track (the loaded track to a connected drive), Export Loop As WAV (the playing loop, 16-bit), Active Loop Playback (on: the track's active loop engages when playback reaches it; a saved loop's loop icon in the MEMORY / HOT CUE list makes it the active loop, red, one per track, exported to the drive for CDJs) and Click on the waveform for PLAY and CUE (on: a click on the overview while paused also sets the cue point there). The open tab of CUE/LOOP | GRID is grey like its row, the other black. Hot cues are green everywhere (pads, waveforms, Preview column, cue list), as rekordbox shows them by default;
  - right panel with MEMORY, HOT CUE and INFO tabs;
  - playback;
  - scrolling detail waveform and an overview you can click to seek; the ☰ menu and Preferences › Color switch the colour scheme: BLUE (bass deep blue, mids cyan, highs white) and RGB (bass red, mids green, highs blue) draw the signal itself as a line, so close up a bass note shows as a curve, as the players draw them; 3Band overlays the low (blue), mid (amber) and high (white) bands. The Preview column of the track list follows the mode (3Band stacked from the bottom, as rekordbox's list shows it);
  - high-resolution waveforms computed from the decoded audio when a track loads (600 frames per second, low / mid / high bands split at 200 Hz and 4 kHz): kicks show red with their jagged decay, mids green, highs blue; quiet parts stay low; columns are fixed in track time and joined into one mesh, so the waveform scrolls smoothly without flicker;
  - the detail view shows about 8 seconds, as rekordbox's (RST returns to it), with a line on every beat and red lines with markers on each bar's first beat;
  - the overview has a translucent peak outline and a bright body coloured by the bands;
  - dragging the detail waveform works like a hand on a record: the waveform follows the mouse, and the sound is a smooth vinyl-style scrub that is silent when the hand stops; the wheel zooms;
  - CUE behaves like on a CDJ:
    - while playing, CUE returns to the cue point and stops;
    - when paused at the cue point, the track plays while CUE is held and returns on release; pressing PLAY while CUE is held keeps it playing;
    - when paused elsewhere, CUE sets a new cue point, on the beat when quantize is on;
  - hot cues A–H (a hot cue set while a loop is active becomes a hot loop); pressing a hot cue while paused jumps to it and plays on, as rekordbox's default (Preferences › Advanced › Other › HOT CUE: Gate Cue plays it only while held, Smart Cue makes the called hot cue the cue point); the overview marks the active loop with a red line under its flag;
  - beat loops with ½, ×2 and EXIT;
  - memory cues;
  - quantize;
  - GRID mode (the CUE/LOOP | GRID switch under the transport), laid out as rekordbox's GRID EDIT / PHRASE EDIT row with drawn icons, each control at the same share of the width:
    - ▼1 puts beat 1 exactly at the playhead; the BPM field (drag or type); TAP;
    - move the grid by 5 ms (Shift: 1 ms), or Shift+drag the waveform to move it by hand;
    - wider/narrower beat interval (±0.01 BPM, Shift: ±0.1), ×2 and ×½;
    - grid from here (lit yellow while set) for tracks whose tempo changes: edits then apply from that beat on, as a new tempo section (shown on the waveform with its BPM); the next button removes later sections;
    - undo / redo, undo all, the metronome (blue while on) and the grid lock (also kept through re-analysis);
    - PHRASE EDIT: CUT starts a new phrase at the bar under the playhead, the menu sets the kind of the phrase at the playhead (and holds the mood, High or Mid, and "Detect again"), CLEAR joins the phrase to the one before. Edits are stored with the analysis and exported as `PSSI`; a grid edit detects the phrases again;
  - the deck can be hidden from the layout menu;
  - Space plays and pauses.
- **Browser:**
  - rekordbox's default columns: Preview (colour waveform), Artwork, Title, Artist, BPM, Comments, Rating, Time, Key, Date Added;
  - the Preview column plays the track: click or drag on its waveform to listen from that point (the deck pauses), the played part dims, and ■ at the bottom left stops it; starting the deck stops the preview;
  - hot cues show on the Preview waveform as lettered tags (hot loops with a bar under their length); clicking a tag plays from that cue, and hovering shows its time and name;
  - keys that mix with the loaded track are lit green;
  - columns can be configured (right-click a header) and sorted;
  - search with ⌘F;
  - star ratings and colour labels;
  - Track Information editor, which also edits several tracks at once. With "Also write to the audio files' tags" (on by default, also in Preferences › Advanced) the changed fields — title, artist, album, genre, label, remixer, composer, key, year, comments — go into the file's own tag (ID3, Vorbis comments or MP4). Everything else in the tag, such as cue data other DJ software keeps there, is left as it is;
  - keyboard: arrows, Enter loads the deck, ⌘A selects all, Delete removes;
  - drag tracks onto playlists, or reorder them inside a playlist.
- **History:**
  - a track goes into today's list (`HISTORY YYYY-MM-DD`) after 5 seconds of playback;
  - a history list can be saved as a playlist or deleted;
  - history that players recorded on the drive can be imported from the device view.
- **My Tag:**
  - default categories as in rekordbox (Genre, Components, Situation);
  - the "🏷 My Tag" panel tags selected tracks or filters the list (AND or OR);
  - tags can be created, renamed and deleted;
  - My Tag column and a submenu in the row context menu;
  - Track Type in the row context menu (Oneshot Sample / Loop Sample / Normal Track), marked → / ↩ in the first column; a sample loaded into a sampler slot sets the slot's play mode;
  - tags are exported to `exportExt.pdb`.
- **Playlists:** folders, nested to any depth. Drag a playlist onto a folder or onto the PLAYLISTS header to move it; rename, delete and export from the right-click menu.
- **USB export:**
  - audio goes to `/Contents/Artist/Album/`; two files whose paths differ only in case get their own names (` (2)`), since FAT32 and exFAT ignore case;
  - ANLZ `.DAT`/`.EXT`/`.2EX` files hold the beat grid, waveforms, hot cues, memory cues and loops (PCOB plus PCO2 with comments);
  - `export.pdb` holds the playlist tree with folders, artwork (`PIONEER/Artwork`) and keys.
  - `exportExt.pdb` holds My Tag;
  - history recorded by players in `export.pdb` survives a re-export;
  - the databases are written to a temporary file, flushed to the drive and renamed into place, after the audio and analysis files are flushed, so a drive pulled out mid-write keeps the old databases or the new ones;
  - long and non-ASCII (UTF-16) strings in `export.pdb` rows start on four-byte boundaries, as rekordbox writes them.
  - Exporting again adds to the drive. The `PIONEER/rekordcraft.json` manifest makes this work.
- **Menu bar** laid out as rekordbox's (on Windows the same menus sit in the window, with Preferences and Exit under File and About under Help):
  - rekordcraft: About, Preferences… (⌘,), Hide, Quit;
  - File: Import ▸ (Track, Folder, Playlist), Library ▸ (Backup, Restore, Show Backups in Finder), Manage Missing Tracks, Display Duplicates, Export Collection in xml format (with or without the beat grid, as set in Preferences › Advanced);
  - View: Full Screen, the player layouts, My Tag, Related Tracks and the vertical or horizontal sub-browser, ticked when on;
  - Track, for the selected tracks: Analysis Lock ▸ Enable / Disable, Add to Playlist ▸, Export Track, Analyze Track, Reload Tag, Remove from Collection, Show in Finder, Relocate, Auto Relocate;
  - Playlist: Import Playlist (m3u / m3u8), Export Playlist, Export playlist to file (m3u8), Renumber track order, Create New Playlist / Intelligent Playlist / Folder, Delete;
  - Help: Keyboard Shortcuts and the project page.
- **Preferences** laid out as rekordbox's (View, Audio, Analysis, DJ System, Keyboard, Advanced). Only the settings rekordcraft has are shown: rekordbox's features it lacks (cloud, plan, recordings, streaming, DUAL PLAYER, Request Catalog …) have no buttons or pages at all. DJ System › General sets what the players show for the exported drive: waveform colour (BLUE, RGB or 3Band), waveform current position (LEFT or CENTER) and waveform divisions (Time Scale or Phrase).
- **Library upkeep** (EXPORT ▾ → Library, or the File menu):
  - **Missing files**: tracks whose file is gone show ⚠ in red; "Missing files (N)" lists them. "Relocate missing files" looks for them by file name (and size, when several files share the name) in the search folders of Preferences › Advanced › Auto Relocate Search Folders (the Music, Movies and Desktop ticks and the specified user folders; Music, Desktop and Downloads at first); "Relocate from folder…" searches one folder; right-click → Relocate… points one track at a file by hand. Cues, grids and playlists stay with the track;
  - **Find duplicates**: tracks with the same artist and title (case, punctuation and spacing ignored) and lengths within 2 s, or with the same file size and length, listed group by group;
  - **Backups**: the collection (library.json, analyses with grid edits, artwork) is copied to `backups/<date time>` in the library folder once a day at start and on "Back up library"; the last 10 are kept. On APFS the copies are clones and take almost no space. "Restore from backup" puts one back after backing up the current collection;
  - **Sync drive with playlists**: brings a drive exported by rekordcraft in line with the collection. Playlists on the drive that are still in the collection get their new tracks, order and removals; playlists deleted from the collection are removed; tracks no playlist or hot cue bank needs any more are deleted from the drive. Tracks exported on their own stay while they are in the collection. A summary is shown before anything changes.
- **Updates** (Help › Check for Updates…, and at start unless Preferences › Advanced › Other › Updates is off): the newest release on GitHub above this version, pre-releases included, is shown with its notes. Install and Restart downloads this system's zip with `curl`, checks it against the release's `SHA256SUMS` (and on macOS the app's version and signature), puts it in place of the installed app (macOS `rekordcraft.app`, Windows `rekordcraft.exe`; the old copy is kept until the swap succeeds) and starts it when rekordcraft quits. Skip This Version stops the start-up check offering that version. A copy run from a build folder is not updated.
- **Device view:**
  - shows the playlists and tracks on the drive and its free space;
  - the track list has the collection list's columns (the ones chosen there), filled from the drive itself: texts from its database, the Preview waveform with hot cue letters and memory cues from the track's ANLZ files, the cover from `PIONEER/Artwork`; a click on a column header sorts by it, a second click reverses, a third goes back to the drive's order; the path on the drive shows on hover;
  - a double-click (or Load to Deck) loads a drive track into the player; a track that is not in the collection is played from the drive with the drive's beat grid, waveforms and cues, as rekordbox does, without adding it to the collection (edits to it last until the app is closed, and it does not go into the history); drive tracks can also be dragged onto a deck;
  - a DJ controller browses a drive as it browses the collection: the browse knob moves over the drive's list (with SHIFT, over All Tracks and the drive's playlists, history and hot cue bank lists) and LOAD loads the track under it, from the drive when it is not in the collection;
  - removes tracks or playlists from the drive;
  - Eject; on Windows it is the system's safe removal (as Explorer's Eject: a program with a file open on the drive keeps it, and the message names it);
  - on Windows only external drives are listed: removable ones (USB sticks, SD cards) and drives on USB, FireWire or SD buses (SSDs in USB cases report themselves fixed); internal disks, network shares and optical drives are not;
  - on a drive rekordbox prepared, shows rekordbox's tracks, playlists and history; exports keep that library and back up its databases to `PIONEER/rekordbox/backup-<time>/` before the first write.

The library is stored in `~/Library/Application Support/rekordcraft/` (Windows: `%APPDATA%\rekordcraft`). The project used to be called rekordrs: a library in `~/Library/Application Support/rekordrs/` is moved there on first start, and drives exported then (with `PIONEER/rekordrs.json`) are still recognised; the next export renames that file.

## Verification

`cargo test` checks:
- that the generated tables (colours, browse menu, history) match a real rekordbox export byte for byte;
- the ANLZ folder hash against rekordbox paths;
- that `export.pdb` and ANLZ read back with an independent parser (`rekordcrate`), including multi-page tables, Cyrillic text and the masked `PSSI` phrases;
- phrase detection on a synthetic Intro / Down / Chorus / Down / Chorus / Outro track;
- tempo, first beat and bar start on synthetic tracks;
- key detection on synthetic chords.

To measure tempo and grid detection against rekordbox's own analysis of the same files (its `ANLZ0000.DAT` files under `~/Library/Pioneer/rekordbox/share`, matched to the rekordcraft library by file name):

```sh
cargo run --release -p rekordcraft-core --example bench_grid -- 120
```

and key detection against the keys in the library (from rekordbox or the tags):

```sh
cargo run --release -p rekordcraft-core --example bench_key -- 1200
```

To dump any `export.pdb`:

```sh
cargo run -p rekordcraft-core --example dump_pdb -- /Volumes/USB/PIONEER/rekordbox/export.pdb
```
