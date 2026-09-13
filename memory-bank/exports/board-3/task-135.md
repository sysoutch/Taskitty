# Task: improve "edit task" window (id=135)

> Exported from Taskitty at `2026-09-13T13:47:03.922Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-13T10:22:05.449Z

## Description

_No description._

## Comments (2)

> **Rainer** — 2026-09-13T12:17:31.227Z
> Scope decision (unspecced improvement card): inline renaming of checklists and checklist items in the edit-task window. rename_checklist already existed on backend+IPC but had no UI affordance; todo rename did not exist at all - both were listed as remaining Unity parity work (README audit + 2026-09-02 entity CRUD audit). Implementation: mutate::rename_todo, rename_todo IPC command, frontend ipc wrappers for both, pencil buttons on checklist headers and item rows with an inline input (Enter/blur commits, Escape cancels), CSS for the inputs, backend test coverage. No API surface change - checklist mutations are desktop-only by design.

> **Rainer** — 2026-09-13T12:53:18.286Z
> Cause: Card 135 asked to improve the edit-task window by making checklist names and todo item names editable inline — previously both were read-only in the editor (only deletable), so fixing a typo meant deleting and re-adding the whole list or item.
> Solution: Implemented inline rename for both checklist headers and todo rows in frontend/src/editor.rs, following the existing board/list/task rename pattern: a pencil button (shown on hover) swaps the name for a prefilled, autofocused input; Enter or blur commits, Escape cancels. Backend gained rename_checklist / rename_todo commands (src-tauri mutate.rs + lib.rs) with unit tests against real SQLite, plus typed IPC wrappers in frontend/src/ipc.rs. Live-verified the full interaction flow in browser mode against a scratch card: prefilled value, autofocus, draft updates on input, commit dispatch, and cancel — which surfaced an Escape propagation bug (the app-root handler closed the whole editor overlay when cancelling a rename), fixed with stop_propagation so Escape only cancels the inline edit.
> Findings: The app root has a global Escape keydown that closes transient surfaces (documented in README) — any inline input inside the task editor must stopPropagation on Escape, or cancelling an edit also closes the modal. Browser mode is well suited to verifying UI mechanics of desktop-only commands: commits fail cleanly at the IPC layer ("not running inside Tauri"), which proves the dispatch wiring without touching data; the actual DB write path is covered by unit tests executing the same SQL. The editor reopens with a fresh snapshot after every mutation (pre-existing behavior), so details foldouts reset to their collapsed state — consistent across all flows, including this one.

