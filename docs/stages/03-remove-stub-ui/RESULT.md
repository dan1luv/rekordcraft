# Stage 03 — Remove stub UI — RESULT

Status: code done, tests pass; **manual walk through the UI by the owner pending**.

## What was done

- Left strip: only Collection, Playlists, Related Tracks, rekordbox xml, Explorer, Devices,
  Histories. Track Suggestion, Apple Music, Streaming, Recordings, Cloud Library, Cloud Sync and
  the Mobile devices / Sync Manager icons are gone. `Section` keeps the removed variants so
  0.8.x prefs load; `shown_section` sends a saved removed or hidden section to Playlists.
- Sidebar toolbar: REQ is gone; the palette banks and ☰ moved left one slot. A saved
  `palette_src = 1` lights TAG and shows the Tag List.
- Player layout menu: DUAL PLAYER is gone (and `PlayerLayout::Dual`, never selectable).
- Menu View: the Appearance submenu is gone.
- Preferences: categories PLAN and CLOUD, tabs Audio › Input/Output, Analysis › CUE Analysis,
  DJ System › Sort / Column / My Settings / Other, Advanced › Recordings are gone; every
  padlocked row and the cards left empty; the Language drop-down (English only), the fixed
  Dark radio and the always-on "BPM / Grid" box; the Layout toggles of the removed sections.
- The padlock helper of sidebar rows (`section_item`'s `lock`, always false) is gone.
- `docs/FEATURES.md`: no DUAL PLAYER, Appearance or locked settings.

## Deviations from PRD / TRD

- Also removed the dead `lock` parameter of `section_item` and `draw_lock` (padlock drawing
  no caller used).
- The DJ System › Category tab stays: it shows what the players get ("Active on the players:
  …"), which is a note, not a stub.

## How it was checked

- New tests in `crates/app/src/sidebar.rs`: the strip has no stub section; a removed or hidden
  saved section opens Playlists; a 0.8.x prefs file with `sidebar_section: "AppleMusic"`,
  `palette_src: 1` and removed hidden sections loads.
- `cargo test --workspace` and `cargo clippy --workspace --all-targets`: clean.
- Grep gate over `crates/app/src`: no `locked(`, `LOCKED`, "not available", Request Catalog,
  DUAL PLAYER or Appearance left (only the beat-grid lock, a real feature).
- Manual walk (each Preferences category and tab, "Reset to default settings" on DJ System and
  Advanced tabs, the strip, the layout menu, the View menu): **to be done by the owner**.

## Known issues and debt

- README's "Limitations" list still names Sync Manager / LINK export as missing; that is true
  and stays.
