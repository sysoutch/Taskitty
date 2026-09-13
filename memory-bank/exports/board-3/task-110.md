# Task: when moving a task, in the notification overlay show a link "Go there..." which when clicked scrolls to the list where the task was moved, or when moved to another board, it should go to that board and then scroll to the relevant list (id=110)

> Exported from Taskitty at `2026-09-13T12:55:19.109Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-09T08:32:20.843Z

## Description

_No description._

## Comments (2)

> **Rainer** — 2026-09-09T19:01:41.917Z
> User report: "Go there..." only works for same-board moves; after a cross-board task or list move it does nothing. Root cause found: `cross_board_task_move` and both list-to-board drop handlers set the status text but never `m.move_notice`, so no action was offered at all. Fix in flight: set `MoveNotice { board_id, list_id }` on all three paths (the overlay root now carries `data-board-id`), and `go_to_moved_list` switches `active_view` back to Boards first and retries centering up to ~7s after the board switch. Will verify live via CDP.

> **Rainer** — 2026-09-09T22:46:51.960Z
> Verified end-to-end via CDP (23/23 checks): same-board moves show 'Card moved' + 'Go there...' which scrolls the destination column into view; cross-board task moves show 'Task moved to board' + 'Go there...', switch to the destination board and center the target list (fixed a sign error in center_on_list: scroll target is list_content_left - center_shift, not +). List drags onto another board's row now also set MoveNotice {board_id, list_id} — verified with 12/12 checks including column centering. Gotcha baked in: MoveNotice must be set AFTER set_status() because a fresh status clears pending actions; go_to_moved_list() switches active_view back to Boards first and retries longer for lazy-loaded boards.

