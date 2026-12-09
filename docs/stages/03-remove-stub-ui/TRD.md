# Stage 03 — Remove stub UI — TRD

How the [PRD](PRD.md) is built. All changes are in `crates/app`.

## Sidebar (`sidebar.rs`)

- `Section` keeps all its variants: `prefs.sidebar_section` and
  `settings.hidden_sections` are saved with serde, and an unknown variant would fail the
  whole prefs file. Removed sections leave `Section::ALL` (the strip) instead; `ALL` becomes the
  7 working sections (Collection, Playlists, Related, rekordbox xml, Explorer, Devices,
  Histories).
- The removed variants stay in `title`/`tooltip`/`draw_section_icon` only as far as the
  compiler needs (`match` must be total): they fold into one `_` arm or a short shared arm.
  `Section::locked` and the padlock drawing on the strip go.
- Section body: a saved removed section (or a hidden one, as today) falls back to Playlists;
  the `_ => "Not available in rekordcraft"` body goes.
- Bottom of the strip: the Mobile devices and Sync Manager icons go.
- Toolbar: REQ goes; TAG keeps its place, the three palette banks move left by one slot.

## Palette bar (`browser.rs`)

- `palette_src` values stay (0 Tag List, 2–4 banks) so saved prefs keep meaning; a saved `1`
  (REQ) is read as the Tag List: the non-bank branch always shows the Tag List, and the Request
  Catalog text and bar go.

## Deck (`deck.rs`)

- `PlayerLayout::Dual` goes from the layout menu list and from the enum (it could never be
  selected, so it is never saved); its label and icon arms go.

## Menu bar (`menubar.rs`)

- View › Appearance submenu goes.

## Preferences (`preferences.rs`)

- `CATS` drops PLAN and CLOUD (indices 6, 7; Keyboard 4 and Advanced 5 keep theirs);
  their pages and icons go.
- `tabs_of`: Audio → `["Configuration"]`, Analysis → `["Track Analysis"]`, DJ System →
  `["General", "Category", "Device"]`, Advanced → `["Database", "Browse", "Other"]`. The
  `match` arms of `page_dj_system` and `page_advanced` are renumbered to the new tab
  indices; `reset_page` keeps working: `(3, 0)` General, `(3, _)` Device, `(5, _)` Browse as
  before.
- Every `locked(...)` row goes, then any card left empty, then `locked()` and `LOCKED`.
- Language card, the fixed `Dark` radio (whole Appearance card) and the fixed "BPM / Grid"
  check box go.
- Layout card: the toggles for the removed sections go.
- `prefs_cat` / `prefs_tab` are not saved, so no migration.
- Module doc comment: no longer says locked settings are shown.

## Docs

`docs/FEATURES.md`: drop the mentions of DUAL PLAYER (locked), REQ / Request Catalog, locked
strip sections, padlocked settings, Appearance; README if it mentions them.

## Test plan (TDD)

UI drawing is not unit-tested in this crate; the parts with logic get tests first:

1. `Section::ALL` holds no stub section (unit test in `sidebar.rs`).
2. Loading 0.8.x prefs JSON with `sidebar_section: "AppleMusic"`, `hidden_sections:
   ["Recordings"]`, `palette_src: 1` succeeds, and the shown section resolves to Playlists
   (a small `fn shown_section` tested directly), the palette shows the Tag List.
3. `cargo test --workspace`, `cargo clippy --workspace --all-targets` clean.
4. `grep` gate: no `locked(`, `LOCKED`, "Not available in rekordcraft", "not available in
   rekordcraft" left in `crates/app/src`.
5. Manual: run the app, open each Preferences category and tab, the strip, the layout menu,
   the View menu; screenshots before/after are not kept in git.

## Risks

- Renumbered Preferences tabs mismatch their pages or reset: checked by opening each tab and
  pressing "Reset to default settings" on the changed ones.
- A saved section enum value from an older version that no longer parses: avoided by keeping
  the variants.
