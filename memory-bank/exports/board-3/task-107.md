# Task: memory bank markdown exports should go to a subfolder for each board, so currently board-3.md and list-6.md should go to exports\board-3 folder (id=107)

> Exported from Taskitty at `2026-09-14T17:08:35.565Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-08T23:27:08.519Z

## Description

_No description._

## Comments (1)

> **Rainer** — 2026-09-09T00:45:11.419Z
> Implemented per-board subfolder layout for memory-bank Markdown exports (card 107). Moved the existing snapshots into their board folder with git mv so history is preserved: memory-bank/exports/board-3.md -> memory-bank/exports/board-3/board-3.md and memory-bank/exports/list-6.md -> memory-bank/exports/board-3/list-6.md (list 6 "Doing" belongs to board 3 "General", confirmed from the export header). Updated the convention docs so future exports follow the layout: .agents/skills/taskitty/SKILL.md — both the session-start bullet and the Memory-bank convention section now specify memory-bank/exports/<board-id>/, one subfolder per board, never loose in exports/, with a concrete --out example; memory-bank/exports/README.md documents the same layout. Verified: directory tree shows both snapshots under exports/board-3/ alongside README.md at the top level only; repo-wide scan (md/cjs/ps1/json) found no remaining references to the old flat paths; git status shows clean renames (R). No code change was needed — export-markdown already writes to an explicit --out path, so this is a docs + file-placement convention change.

