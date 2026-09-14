# Task: in workflow routing, append another div block to display what should happen when we move a task to a specific list:
"Change the status of a task when moved to a list"
then checkbockes for "Done", "Doing" and "On Hold" (id=102)

> Exported from Taskitty at `2026-09-14T18:06:33.790Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-08T22:25:35.098Z

## Description

_No description._

## Comments (1)

> **Rainer** — 2026-09-09T00:30:49.247Z
> **Outcome:** The Workflow routing popover now displays a read-only section "Change the status of a task when moved to a list" with checkboxes for Done, Doing and On Hold. Each row shows its configured target list (e.g. `when moved to "Done"`) or `rule off` when no rule is set — so the board's routing state is visible at a glance next to the rule editors. Backend: moving a card into or out of a workflow target list now updates its status in both directions, applied identically by single-card moves and bulk "move all tasks".
> 
> **Relevant files:**
> - `src-tauri/src/mutate.rs` — `apply_move_status_rule()` + hooks in `move_task` / `move_all_tasks` (done flag + done_datetime when entering/leaving the Done target, doing/on-hold flags for their targets)
> - `frontend/src/board.rs` — display block rendered inside the Workflow routing popover from the board's workflow rules
> - `frontend/style/scss/views/_reports.scss` — `.workflow-move-status` / `.move-status-hint` styles
> - `src-tauri/src/lib.rs` — regression test `moving_cards_into_workflow_target_lists_updates_their_status`
> 
> **Verification:**
> - `cargo test -p taskitty`: 28/28 passed, including the new regression test covering move into Done (done + timestamp), move out of Done (undone), Doing and On Hold flag set/clear.
> - Live browser check at http://127.0.0.1:3000 on board General (id=3): block renders with all three rows checked, hints `when moved to "Done" / "Doing" / "On Hold"` matching the board's configured rules; checkboxes are display-only (disabled).
> - Release `taskitty-api` sidecar rebuilt so the CLI-launched API carries the new move logic.

