# rekordcraft

A rekordbox 7 clone in Rust: library, analysis, USB export and a Performance mode (decks,
mixer, effects, sampler, controllers). The goal is to behave like rekordbox, taken from its
data and the live app. Layout: `crates/core` (library, analysis, export), `crates/engine`
(audio), `crates/control` (MIDI/HID controllers), `crates/app` (egui UI),
`assets/controllers` (Mixxx mappings plus our overrides), `docs/re-notes` (format notes).

## Hard rules

- **Never commit or push to `main`.** It is protected. One fix = one branch from `main` =
  one pull request; the owner merges. No force push, no rebase of pushed branches.
- **Licence is GPL-3.0-or-later.** Code from Mixxx and rbxport (both GPL-2.0-or-later) may be
  ported: keep its copyright notice and say in a comment where it came from.
  Never paste decompiled rekordbox code; describe behaviour in your own words only.
- Commit or push only when the task says to. Don't touch unrelated files, don't reformat
  code you did not change, don't bump versions or dependencies.
- Keep the user's private data out of code, commits and PRs (emails, paths with names,
  track lists).

## Checks (must pass before a PR)

```sh
cargo test --workspace
cargo clippy --workspace --all-targets   # no new warnings; the binrw future-incompat note is known
```

Run `cargo fmt` only on files you changed.

## Finding and fixing bugs

1. Prove the bug first: write a test that fails on `main`. A suspicion you cannot turn into
   a failing test is not fixed: list it in the PR or report with the file, line and reason.
2. Fix with the smallest change that makes the test pass. Keep the test.
3. One bug per PR. Title says what was wrong; the body gives the symptom, the cause, the fix
   and how it was checked.
4. Don't "improve" behaviour that looks odd but may copy rekordbox on purpose (comments often
   say so). If unsure, report it instead of changing it.

Good targets:
- Panics on user data: `unwrap()`/indexing in file parsing (`crates/core`: pdb, anlz,
  rbxml, library, analysis), bad or truncated files, empty playlists, odd tags.
- Export correctness (`export.rs`, `pdb.rs`, `anlz.rs`) against the format notes in
  `docs/re-notes/pdb.md` and `docs/re-notes/anlz.md`.
- Gaps listed in `docs/re-notes/manual-gaps.md`, one item per PR.
- Clippy findings that are real bugs (not style).

Areas that need the owner's hardware and ears, so report, don't change, unless the task
names them: audio timing and DSP in `crates/engine`, scratch/jog and controller scripts in
`crates/control` and `assets/controllers`. Files in `assets/controllers` that come from
Mixxx are synced by `scripts/sync-mixxx-controllers.sh`; fix our own `*-RB-*`-style
override files, not the Mixxx originals.

## Delegation

The main agent leads planning, design, integration and final review.
Delegate routine work to the project subagents below when it saves substantial
reading or implementation work. Handle quick tasks directly.

- Use `scout` (gpt-6-luna, low) for broad searches, log analysis, test
  diagnostics, documentation, translations and simple tests from a clear spec.
  Keep research read-only. Explicitly name any files it may edit.
- Use `implementer` (gpt-6.2-sol, low) for well-specified Rust changes,
  local refactors, regression tests and mechanical Clippy fixes.
- Keep rekordbox reverse engineering, audio (crates/engine), controller logic
  (crates/control and assets/controllers), complex debugging and changes across
  subsystems with the main agent.

Give each helper a self-contained task with only relevant paths, constraints
and acceptance checks. Start with fresh context. Use at most two helpers at
once, with disjoint edits. Helpers must not delegate further.
Review the diff and check results before reporting. Avoid repeating searches
or checks unless results are incomplete or the code has changed.
