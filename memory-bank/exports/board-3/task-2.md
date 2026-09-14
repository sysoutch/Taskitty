# Task: i also need presets for default lists, we have that also in our unity version, so u can chec there if needed. there should be a button to import presets in the empty board, and when a list is added remove that. also extend the settings with tabs so we can add more settings there later (id=2)

> Exported from Taskitty at `2026-09-14T18:06:33.790Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-02T17:49:11.982Z
- **Tags:** Feature

## Description

_No description._

## Comments (1)

> **unknown** — 2026-09-02T17:51:42.453Z
> Implemented Unity-compatible empty-board list preset and Settings tabs. The preset creates Done, Doing, High Priority, Normal Priority, Low Priority, Ideas + Nice to have, and On Hold; it vanishes as soon as any list exists. Desktop imports wire Done/Doing/On Hold workflow routing. Settings now separates Automation API and General. Updated frontend/src/board.rs, frontend/src/app.rs, settings/kanban SCSS, README.md, and memory-bank docs. Verified: npm run css, cargo check -p taskitty-frontend --target wasm32-unknown-unknown, and cargo test -p taskitty-frontend (25 passed). Manual desktop/browser interaction remains pending.

