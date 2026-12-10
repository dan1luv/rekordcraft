# Stage 04 — Apple Music — PRD

## Why

DJs keep their music in Apple Music (Music.app) and build playlists there. rekordbox shows
that library in its tree, so tracks can go to the collection and to a USB drive without
exporting files by hand. rekordcraft had only a stub section for it (removed in stage 03).
The owner also wants to edit Music's playlists from rekordcraft, so that changes show up
in Music.app too. rekordbox cannot do that.

## User stories

1. As a DJ on a Mac, I open the Apple Music section and see my Music playlists and folders,
   as in Music.app, plus "All Tracks".
2. I click a playlist and see its tracks: title, artist, album, genre, BPM, time.
3. I select tracks and add them to the rekordcraft collection.
4. I import a whole Music playlist (or a folder of playlists) as a rekordcraft playlist.
5. I export a Music playlist to a USB drive in one step. rekordcraft imports it first, then
   exports it as usual.
6. I double-click a track to play it in a deck.
7. I edit a Music playlist from rekordcraft: add tracks, remove tracks, change their order.
   Music.app shows the same change.
8. I can tell which tracks cannot be used, because their file is not on this Mac or its
   drive is not connected.

## Flows

- **Open the section.** On the first open, rekordcraft reads the Music library in the
  background. macOS asks once for access to the media library. A "Refresh" row reads it
  again. If access is denied, the section says so and tells where to turn it on (System
  Settings › Privacy & Security › Media & Apple Music).
- **Add to Collection** (selected tracks, context menu or drag onto Collection): new files
  are added and analysed as usual; a file already in the collection is not added twice.
- **Import Playlist** (context menu on a Music playlist or folder): the playlist goes into
  an "Apple Music" folder in the collection, with the same name and the same sub-folders.
  Its tracks are added to the collection first. Importing it again updates that playlist
  (same name and place); it does not make a second copy.
- **Export to <drive>** (context menu on a Music playlist, or drag onto a drive): Import
  Playlist, then the normal export of that playlist to the drive.
- **Play.** A double-click adds the track to the collection and loads it into a deck. (A
  deck plays only collection tracks; loading without adding is a separate, later task.)
- **Edit a Music playlist** (only a plain playlist the owner made: not smart, not a folder,
  not one of Music's own lists such as "Music" or "Library"):
  - add: drag tracks from another Music playlist, or from the rekordcraft collection, onto
    the playlist in the tree. A collection track whose file is not in Music yet is added
    to the Music library first;
  - remove: select tracks, then Delete or "Remove from Playlist". The tracks stay in the
    Music library;
  - reorder: drag rows inside the playlist.
  Music.app may start if it is not running. macOS asks once to let rekordcraft control
  Music. While a change runs, the list shows it is busy; if it fails, the list shows Music's
  playlist as it really is and the status bar says why.

## Acceptance criteria

1. The Apple Music section is back on the left strip on macOS, with an icon. It is not shown
   on Windows.
2. The tree shows the owner's Music playlists and folders in Music's nesting, and "All
   Tracks". Music's own lists (Music, Movies, TV Shows, Audiobooks, …) are hidden.
3. Tracks with no local file (streaming, cloud-only, DRM) are not listed. The count of
   tracks hidden for that reason is shown under the list.
4. Tracks whose file is missing are shown grey. They cannot be added, imported, exported or
   added to a Music playlist; when an action skips them, the status bar gives the count.
5. Add to Collection, Import Playlist and Export to drive work as in "Flows"; importing the
   same playlist twice leaves one copy.
6. Add, remove and reorder in a Music playlist change the playlist in Music.app (checked by
   reading Music back), and keep the tracks in the Music library.
7. Smart playlists, folders and Music's own lists cannot be edited: their rows offer no
   edit actions and dropping on them does nothing.
8. Without media library access, or without permission to control Music, the section shows
   a clear message, and nothing crashes.
9. All current tests still pass; old saved settings still load.

## Out of scope

- Creating, renaming or deleting Music playlists or folders.
- Editing track tags (title, artist, …) in Music.
- Keeping an imported rekordcraft copy in sync with Music automatically (import again to
  update it).
- Windows iTunes.
- Loading a track into a deck without adding it to the collection.
- Artwork from Music (rekordcraft reads artwork from the file, as for any track).
