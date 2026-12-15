# rekordcraft

## Delegation

The main session (Opus) plans, decides and reviews; routine work goes to cheaper agents.

- Searches and reading many files, grepping logs or test output: delegate to the `scout` agent (Haiku).
- Mechanical edits with a clear spec, tests from a given spec, clippy fixes, docs updates: delegate to the `implementer` agent (Sonnet).
- Keep in the main session: rekordbox reverse engineering (Ghidra, decompiled notes in docs/re-notes), the audio engine (crates/engine), controller logic (crates/control, assets/controllers), design decisions, changes that span several subsystems, and reviewing every subagent result before reporting it.
- Do it yourself instead of delegating when it takes only a few tool calls: a subagent starts without context.
