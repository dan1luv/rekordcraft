# Stage 03 — Remove stub UI — PRD

## Why

rekordcraft copies rekordbox's interface, and so far it also showed rekordbox's features it does
not have: locked or dimmed buttons, sections that only say "Not available in rekordcraft",
settings with a padlock, a check box that cannot be changed. They look like bugs to users and
take space. The owner wants every control without a function removed.

## User stories

1. As a user, every button, section, menu item and setting I see does something.
2. As a user who already set up rekordcraft, my saved settings still work after the update
   (no reset, no crash, no empty view).

## What is removed

| Where | Item | Why it is a stub |
|---|---|---|
| Left strip | Track Suggestion, Apple Music, Spotify (Streaming), Recordings | open a "Not available" text |
| Left strip | Cloud Library, Cloud Sync | dimmed with a padlock, not clickable |
| Left strip, bottom | Mobile devices, Sync Manager | tooltip only |
| Sidebar toolbar | REQ (Request Catalog) | opens a "not available" bar |
| Player layout menu | DUAL PLAYER | locked |
| Menu View | Appearance (Dark / Light) | Dark is fixed, Light is disabled |
| Preferences | categories PLAN and CLOUD | only padlocked rows |
| Preferences | tabs Audio › Input/Output, Analysis › CUE Analysis, DJ System › Sort, Column, My Settings, Other, Advanced › Recordings | only padlocked rows or text about missing features |
| Preferences | the other 22 padlocked rows, and cards left empty by that (Appearance, HOT CUE color, Key detection, Display username, Background color, iTunes, My Tag, Library protection, BEAT/BPM SYNC, HOT CUE, Save this loop as a WAV file) | padlocked |
| Preferences | Language (only "English"), the "BPM / Grid" check box (always on) | cannot be changed |
| Preferences › View › Layout | show/hide toggles for the removed sections | the sections are gone |

## Acceptance criteria

1. None of the items above is shown anywhere in the app.
2. No `locked(...)` row and no "Not available in rekordcraft" text is left in the UI code.
3. Every other control works as before (Preferences pages with working settings keep them; the
   Tag List and palette banks keep working; 1 PLAYER, 2 PLAYER, SIMPLE, FULL BROWSER stay).
4. Saved settings from 0.8.x load: a saved sidebar section that is removed opens Playlists;
   a saved REQ choice shows the Tag List; hidden-section lists with removed names load.
5. The attribute filter (SoundCloud … Video) is unchanged: it filters by track attributes.
6. `docs/FEATURES.md` no longer describes the removed items.

## Out of scope

- Adding any of the removed features.
- Text-only notes that describe what rekordcraft does (e.g. "Active on the players: …").
