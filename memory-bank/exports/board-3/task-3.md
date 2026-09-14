# Task: some lists dont show scrollbar, i guess it happens when task arent loaded yet. other lists are fine. also check my last prompts i gave u about tasks then do it for lists too, the lazy load/unload things when out of view and keep lists same height and show empty tasks and so on (id=3)

> Exported from Taskitty at `2026-09-14T17:08:35.565Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-02T18:16:26.735Z
- **Tags:** Bug

## Description

_No description._

## Comments (1)

> **unknown** — 2026-09-02T18:20:24.642Z
> Implemented stable lazy list shells. Horizontal residency still evicts off-screen task rows and cover data, but every list now retains its full board height, vertical scroll geometry/custom thumb, and a bounded skeleton preview based on authoritative task totals. Removed the parked blank state and content-visibility intrinsic-height swap that could make columns change size when revealed. Updated frontend/src/board.rs, frontend/style/scss/board/_kanban.scss, README.md, and memory-bank docs. Verified: npm run css, npm run wasm, cargo check -p taskitty-frontend --target wasm32-unknown-unknown, and cargo test -p taskitty-frontend (25 passed). Manual desktop scroll/held-thumb validation remains pending.

