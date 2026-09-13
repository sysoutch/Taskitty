# Task: Create follow-up tasks from finishing comment Todos (id=129)

> Exported from Taskitty at `2026-09-13T13:47:03.922Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-11T00:33:54.109Z
- **Start:** 2026-09-13T00:00:00Z
- **Due:** 2026-09-15T00:00:00Z
- **Tags:** Feature, Short task, Automation API, Docs
- **Members:** @Rainer

## Description

When a task's finishing comment (Reflections) contains a filled **Todos** section, each todo becomes a real new task in the list where the finished card was before completion routing moved it.

## Behavior
- Each non-empty line of the Todos text creates one task; leading bullet/number prefixes are stripped.
- Tasks land in the source list (the list the card occupied before being marked done), not the Done target list.
- Applies to both paths:
  - **UI**: Reflections panel after marking a card done — the source list is captured at toggle time, before workflow routing moves the card.
  - **API/CLI**: `POST /v1/tasks/{id}/reflections` with a `todos` section creates them in the task's current list (call reflections before `done`, per the existing convention).
- The API response reports the created ids (`todo_task_ids`) and the CLI prints them.

## Out of scope
- Editing or deleting already-created todo tasks from the finishing comment.
- Changing the existing "Create a Follow-up Task" behavior (single follow-up card with Todos as description stays as is).

## Docs
- Update `.agents/skills/taskitty/SKILL.md` (and `references/cli.md`) to document that Todos lines become real tasks in the source list.

## Comments (1)

> **Rainer** — 2026-09-13T13:43:47.011Z
> Cause: Finishing-comment Todos were plain text — follow-up work noted in a reflection never became tracked cards, so it was easy to lose between sessions. Card 129 asked for each Todo line to become a real task in the list the finished card sat in before completion routing moved it, working from both the UI and the API/CLI path, plus updated skill docs.
> Solution: Added a shared pure helper `parse_todo_lines` in model/src/task.rs (exported from taskitty_model) that splits a Todos section into one title per non-empty line, stripping a single leading list marker (`-`, `*`, `•`, or numbered `1.` / `2)`).
> 
> API path: the reflections handler in src-tauri/src/api.rs now creates one task per parsed Todo line in the card's current list (call before marking done, so that is the source list) and returns `todo_task_ids` in the JSON response.
> 
> UI path: AppModel.done_note_task changed from Option<i64> to a DoneNoteTarget { task_id, source_list_id } struct; the three "mark as done" call sites (two board card buttons + editor Done button) capture the pre-routing list id at toggle time. save_reflections() takes the Todos text + source list and creates one task per line via ipc::add_task, then refreshes boards and reports a status message.
> 
> CLI: both launchers (taskitty-launcher.cjs and taskitty.ps1) now print the created todo task ids in the reflections output. Docs updated in SKILL.md core rules and references/cli.md.
> Troubles: The UI "mark as done" flow could not be exercised end-to-end in browser mode because `toggle_done` has no `/browser-api` fallback — it is a desktop-only Tauri command, so clicking the Done button just surfaced the "not running inside Tauri" status. I verified the UI dispatch wiring up to that IPC boundary and relied on the API path (which shares the same parse + add_task logic) for real data mutation. Locating/scrolling to a specific card in the lazy-windowed board also took several attempts because list columns are individually scrollable `.cards` containers.
> Findings: Verified: cargo test --workspace green (includes 5 new parse_todo_lines unit tests in taskitty-model); npm run check clean for the wasm frontend. Live API verification against the real workspace DB via CLI: scratch card id=143 created in list 8, then `reflections 143 --todos @file` with content "- first follow-up / second follow-up / (blank line) / 3. numbered follow-up" returned "Saved finishing comment id=153 on task 143 (todo tasks 144, 145, 146)". list-tasks 8 confirmed the three new cards ("first follow-up", "second follow-up", "numbered follow-up") in the source list with markers stripped and the blank line skipped. After `done 143`, the card routed to Done (list 12) while all todos stayed in list 8 — proving placement uses the pre-routing source list, not the workflow target. UI path verified up to the IPC boundary: clicking Mark-as-done on a scratch card dispatches toggle_done and fails cleanly with "not running inside Tauri - local server controls are desktop-only", confirming button wiring reaches the (Tauri-only) command; the DoneNoteTarget capture and save_reflections todo creation are compile-verified, and their building block (ipc::add_task browser fallback) is proven working. All scratch cards 141-146 deleted after verification; browser dev server stopped and port 3000 confirmed free.

