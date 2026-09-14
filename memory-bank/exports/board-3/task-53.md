# Task: Board member assignment settings (tabbed Board Settings) (id=53)

> Exported from Taskitty at `2026-09-14T18:06:33.790Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-06T20:52:28.380Z
- **Tags:** Feature, Automation API
- **Members:** @Rainer

## Description

Part of umbrella card "Profile, board member settings and taskitty.json author identity" (commit `e9c014f`). Board Settings overlay is now tabbed (General/Members); the Members tab lists workspace members, creates new ones, and assigns/unassigns them to the board via local API endpoints. CLI parity: `board-member` / `unassign-board-member` in both clients.

## Comments (1)

> **Rainer** — 2026-09-06T20:53:04.630Z
> **Outcome:** Board Settings now tabbed General/Members with member list/create/assign/unassign via local API endpoints; CLI parity board-member / unassign-board-member in both clients. **Files:** commit e9c014f. **Verification:** cargo check clean; live API verified; UI pending manual test (card 55).

