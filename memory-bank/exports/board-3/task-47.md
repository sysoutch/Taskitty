# Task: Umbrella: profile identity, board-member assignment and author fields (id=47)

> Exported from Taskitty at `2026-09-13T12:55:19.109Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-06T13:16:24.584Z
- **Tags:** Feature, Automation API
- **Members:** @Rainer

## Description

User request (2026-09-06): three related identity/settings features.

1) taskitty.json should also include the author name and id, so work recorded for this project via the Taskitty CLI is attributed to a specific member instead of falling back to "the first member". The field must be settable from the desktop Workspaces view (Link this project) and from both release CLIs (`project-config` flags), and the clients must use it when creating tasks (card.author_id) and comments (comment author).

2) In the Taskitty-Rust desktop app the user needs to access their own profile and change its name there. Plan: persist a per-workspace "my member" id in workspaces.json, open a Profile overlay from the rail's user avatar (edit name/description via the existing save_member command; pick an existing member or create one when unset), and attribute desktop comments to that member when set.

3) Board settings need tabs and more options for the user — e.g. assign/unassign members to/from the board. Plan: new `board_member` join table (auto-migrated on open), Board model gains a transient members vector, load_board populates it, mutate add/remove functions, Tauri commands + API routes POST/DELETE /v1/boards/{id}/members[/{member_id}], CLI actions board-member/unassign-board-member in both clients, and the BoardSettingsOverlay reworked into General (name + description) / Members tabs.

Scope: model/src/board.rs, src-tauri schema/query/mutate/lib/api/workspace, frontend app.rs/ipc.rs/workspace.rs + CSS, scripts/taskitty launcher + ps1, package.json aliases, README/SKILL.md docs, this repo's taskitty.json (authorId 1 / Rainer).

## Comments (2)

> **Rainer** — 2026-09-06T20:34:22.357Z
> **Outcome:** All three identity/settings features are complete and committed (`e9c014f`, 25 files). Per-workspace profile (ProfileOverlay: display name/avatar via IPC), tabbed Board Settings with member assignment (General/Members), local API endpoints for member list/create/assign/unassign, and optional author attribution on task/comment creation. Both CLI clients have full parity (`board-member` / `unassign-board-member`, `project-config --author-id/--author-name`, per-workspace config-author rule for add/comment). README + SKILL.md updated; the repo's taskitty.json now carries authorId/authorName (Rainer).
> 
> **Relevant files:** frontend/src/app.rs, workspace.rs (+ board/editor/ipc/report), src-tauri/src/{api,mutate,query,schema,workspace}.rs, model/src/board.rs, scripts/taskitty/taskitty-launcher.cjs + taskitty.ps1, package.json (npm aliases), README.md, .ai/skills/taskitty/SKILL.md, taskitty.json, memory-bank updates.
> 
> **Verification:** `cargo check --workspace` clean; Node/PowerShell client syntax checks pass; live non-UI verification against the rebuilt release sidecar — assign/unassign round-trip via both clients + direct API, CLI-created tasks/comments attributed to Rainer (member 1), project-config author flags round-trip; scratch cards cleaned up. Full release rebuild done and CLI re-synced into target/release/. Live desktop UI check of Profile overlay + Board Settings tabs is pending manual testing by Rainer (CDP automation was blocked by environment instability: app dies when the command session ends, stale instances hold port 9222).

> **Rainer** — 2026-09-06T20:53:19.790Z
> **Split:** Per the new SKILL.md rule (one card per piece of work), this umbrella is now split into per-feature cards — #52 Profile identity, #53 Board member assignment settings, #54 taskitty.json author fields (all done); follow-ups recorded as open cards: #55 Live UI verification (Normal Priority) and #56 Desktop task author attribution (Ideas + Nice to have). This umbrella is kept for history.

