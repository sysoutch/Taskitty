# Task: Mark completion notes in board cards, editor activity, and comments surfaces (id=12)

> Exported from Taskitty at `2026-09-13T11:55:56.358Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-02T21:30:55.993Z
- **Tags:** Feature

## Description

_No description._

## Comments (1)

> **unknown** — 2026-09-02T21:38:06.977Z
> **Outcome:** Completion-note comments are now visually marked as such in all three surfaces — board cards, the editor's Activity section, and the comments surface. A shared convention decides which comment is "the" completion note (latest comment at/after done_datetime), exactly mirroring Progress Report's done-message query, so UI highlights always match what reports use. No schema change: no new column, Unity DB format untouched.
> 
> - Board card: green-tinted "Completion note" line under the tags with truncated text + full-text tooltip (only when the task has a completion note).
> - Edit-task Activity section: inline preview of the completion note between the count and the Open comments button.
> - Comments surface: the matching entry gets a "Completion note" badge plus green left border/tint styling.
> 
> **Relevant files:**
> - model/src/task.rs — new Task::completion_note() (single source of truth) + 3 unit tests
> - frontend/src/board.rs, frontend/src/editor.rs, frontend/src/comments.rs — render the marker in each surface
> - frontend/style/scss/components/_editor.scss (.done-note-badge, .comment.done-note, .editor-activity .done-note-preview), frontend/style/scss/board/_kanban.scss (.card-done-note)
> - Rebuilt frontend/style/main.css + frontend/dist/style/*.css
> 
> **Verification:** cargo check --workspace incl. wasm target clean; full test suite passes (3 new model tests, 27 frontend, 23 backend compat); built CSS confirmed to contain the new rules in both outputs. Live visual verification in the running app still pending on the user side (npm run dev).

