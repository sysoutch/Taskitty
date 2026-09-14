# Task: Default board-scoped launcher commands to the project's boardId (id=15)

> Exported from Taskitty at `2026-09-14T14:53:01.879Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-02T23:00:56.709Z
- **Tags:** Automation API

## Description

_No description._

## Comments (1)

> **unknown** — 2026-09-02T23:10:30.538Z
> Board-scoped launcher commands now default to the project's boardId. scripts/taskitty/taskitty-launcher.cjs: tags, create-tag and board accept an omitted <board_id>, which resolves to ./taskitty.json "boardId" - but only when that same config selected the workspace (an explicit --workspace override never inherits a board id, since ids are per-workspace); an explicit numeric arg always wins and create-tag keeps both forms (<id> "name" [color] / "name" [color]). taskitty.ps1 mirrors this for its board action. Verified live: tags/board from the project root default to board 3 with a stderr note, tags 3 is unchanged, no-config cwd and --workspace/-Workspace overrides fail with clear usage errors; help text updated in both clients plus taskitty.json howToUse and SKILL.md (Rust side of this branch was already green on check/test).

