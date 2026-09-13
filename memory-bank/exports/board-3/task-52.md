# Task: Profile identity: workspace display name/avatar overlay (id=52)

> Exported from Taskitty at `2026-09-13T11:55:56.358Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-06T20:52:28.311Z
- **Tags:** Feature
- **Members:** @Rainer

## Description

Part of umbrella card "Profile, board member settings and taskitty.json author identity" (commit `e9c014f`). Per-workspace profile identity: ProfileOverlay in `frontend/src/app.rs` lets the user set a display name/avatar; persisted via IPC to the backend workspaces table and shown on cards/comments. Docs updated.

## Comments (1)

> **Rainer** — 2026-09-06T20:53:04.555Z
> **Outcome:** ProfileOverlay in frontend/src/app.rs sets per-workspace display name/avatar; persisted via IPC to the workspaces table and shown on cards/comments. **Files:** commit e9c014f (frontend overlays + src-tauri endpoints). **Verification:** cargo check clean; live API verified; UI pending manual test (card 55).

