# Stage 01 — Keep the rekordbox library — PRD

## Why

A DJ plugs in a drive that rekordbox wrote. Before this stage rekordcraft:

- listed folders that are not drives in Devices (`.timemachine`, the hidden `Recovery` volume);
- showed the drive as empty: none of rekordbox's playlists or tracks;
- on export, replaced rekordbox's library with rekordcraft's tracks only — rekordbox's
  playlists disappeared from the players.

The DJ wants to keep using a drive prepared in rekordbox and add tracks from rekordcraft to it.

## User stories

1. As a DJ, I see only my real drives in Devices.
2. As a DJ, I open a rekordbox drive and see its tracks (title, artist, album, BPM, key, time),
   playlists with their folders, and the players' histories.
3. As a DJ, I export tracks or playlists from rekordcraft to a rekordbox drive, and afterwards
   the players show rekordbox's playlists and tracks **and** rekordcraft's.
4. As a DJ, if a song I export is already on the drive from rekordbox, it is not copied again;
   my rekordcraft playlist uses the copy already there.
5. As a DJ, Sync never removes playlists or tracks that came from rekordbox.
6. As a DJ, I can still remove a rekordbox track or playlist by hand (Remove from Device, with
   the usual confirmation).
7. As a DJ, before rekordcraft first writes to a rekordbox drive, a backup of the drive's
   databases is kept on the drive, so I can put them back by hand.

## Flows

**First export to a rekordbox drive.** The drive has `PIONEER/rekordbox/export.pdb` and no
`PIONEER/rekordcraft.json`. rekordcraft copies the databases into
`PIONEER/rekordbox/backup-<date time>/`, reads rekordbox's library, adds the exported items, and
writes the drive. From then on the drive has a manifest and rekordbox's items are marked as
coming from rekordbox.

**Later exports, Sync, removal** work as on any rekordcraft drive, with rules 4–6 above.

## Acceptance criteria

1. Devices lists only volumes mounted under `/Volumes` that Finder shows (macOS); folders that
   are not mount points and `nobrowse` volumes are hidden.
2. A rekordbox drive shows all its tracks, playlists (with folders) and histories.
3. After an export to a rekordbox drive, `export.pdb` read back holds every rekordbox track
   (same path on the drive, same title, artist, album, genre, label, key, BPM, length, rating,
   colour, analysis path, artwork) plus the exported tracks; every rekordbox playlist and
   Hot Cue Bank List with the same tracks in the same order plus the exported ones; the history
   lists as before.
4. rekordbox's audio, ANLZ and artwork files are not changed or moved.
5. A track whose file name and size match a rekordbox track is not copied; the exported
   playlist points to the rekordbox track.
6. Sync's plan never lists rekordbox playlists or tracks for removal.
7. Remove from Device works on rekordbox items and deletes them as for rekordcraft's own.
8. The backup folder holds the drive's `export.pdb`, `exportExt.pdb`, `exportLibrary.db` and
   `exportSyncCore.db` (those that exist) as they were before the first write; it is made only
   once per drive (when there is no manifest yet).
9. The device view's warning says the drive holds a rekordbox library, exports add to it, and a
   backup is made before the first write.
10. The post-export check (`check_device`) reports no problems for rekordbox tracks whose files
    are present.

## Known losses (accepted for this stage)

For rekordbox's tracks, after the first write:

- My Tag values (kept in `exportExt.pdb`) are dropped;
- mix name, release date and DJ play count are dropped;
- the analysis date becomes the export date.

## Out of scope

- Keeping My Tag of rekordbox's tracks (a later stage if needed).
- Keeping rekordbox desktop's link to the drive: rekordbox may not see the rewritten drive as its
  own, and a later export from rekordbox may replace rekordcraft's tracks.
- Restoring the backup from inside the app.
- Windows drive filtering (unchanged: every drive letter but the system one).
