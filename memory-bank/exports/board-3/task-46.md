# Task: API/CLI member support; require tags and members on every task at creation (id=46)

> Exported from Taskitty at `2026-09-13T11:55:56.358Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-06T12:41:10.151Z
- **Tags:** Docs, Automation API
- **Members:** @Rainer

## Description

User request: "tags and members are also important to assign for every task at creation and update if needed later."

Background: the local API exposed tag endpoints but no member endpoints at all (members existed only in the desktop app via Tauri IPC), so an agent could never assign a member through the CLI. The Node launcher had tag actions, but the Node-free PowerShell client was missing them entirely.

Scope:
- taskitty-api: POST /v1/members (list, avatars stripped), POST /v1/members/create, POST /v1/tasks/{id}/members, DELETE /v1/tasks/{id}/members/{member_id} — reusing the existing mutate:: member functions.
- Both release clients: members, create-member "name" [description], member-task <task_id> <member_id>, unassign-member <task_id> <member_id>; launcher also gained untag-task (DELETE endpoint had no CLI surface); taskitty.ps1 gained tags/create-tag/tag-task with the same taskitty.json boardId defaulting as `board`.
- `task <id>` output now prints assigned tags and members by name in both clients.
- SKILL.md: every task gets at least one tag (create if none fits) and a fitting member(s) at creation, updated later when scope changes — session workflow, Creating a task step 6, Updating a task, recording workflow.
- npm aliases for all new actions; README endpoint docs; memory bank entries.

## Comments (1)

> **Rainer** — 2026-09-06T12:42:15.170Z
> **Outcome:** Member management is now first-class in the local API and both release CLI clients, and SKILL.md mandates tags + members on every task at creation (updated later when scope changes).
> 
> - `taskitty-api` gained four member endpoints mirroring the tag pattern: `POST /v1/members` (list; avatar BLOBs stripped to keep responses small), `POST /v1/members/create`, `POST /v1/tasks/{id}/members` (assign, no-op when already assigned), `DELETE /v1/tasks/{id}/members/{member_id}` — all reusing the desktop app's existing `mutate::list_members`/`create_member`/`add_member_to_card`/`remove_member_from_card`.
> - Both clients expose `members`, `create-member "name" [description]`, `member-task <task_id> <member_id>`, `unassign-member <task_id> <member_id>`; the launcher also gained `untag-task <task_id> <tag_id>` (the DELETE tag endpoint previously had no CLI surface), and the Node-free `taskitty.ps1` finally got the tag actions it was missing (`tags [board_id]`, `create-tag ["<board_id>"] "name" [#rrggbb]`, `tag-task`) with taskitty.json boardId defaulting identical to `board`.
> - `task <id>` now prints assigned tags and members by name in both clients, so the names-with-ids reporting rule covers them.
> - SKILL.md: session workflow + *Creating a task* step 6 require at least one tag (create if none fits) and a fitting member(s) (`members`/`create-member`) from the moment a card exists; *Updating a task* and the recording workflow keep both current as scope changes. npm aliases added for every new action; README documents the endpoints.
> 
> **Relevant files:** `src-tauri/src/api.rs`, `scripts/taskitty/taskitty-launcher.cjs`, `scripts/taskitty/taskitty.ps1`, `package.json`, `.ai/skills/taskitty/SKILL.md`, `README.md`, `memory-bank/activeContext.md`, `memory-bank/progress.md`.
> 
> **Verification:** `cargo build --release -p taskitty` clean; CLI clients re-synced into target/release/ (no SKILL.md there). Live round-trips against the rebuilt release sidecar: created member 'Rainer' (id=1) in Taskitty-Rust, assign/unassign round-trip on card 45 plus full tag assign/unassign cycles via both clients on scratch cards (deleted afterwards); `task <id>` output confirmed tags/members lines; a ps1 parser error from defining a function inside the switch was caught by live testing and fixed.

