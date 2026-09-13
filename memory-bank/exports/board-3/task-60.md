# Task: options to move task to a list of another board. when dragging task over board in sidebar, show an overlay menu that displays the lists of that board so we can move the task to that list easily (id=60)

> Exported from Taskitty at `2026-09-13T13:47:03.922Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-06T22:15:52.835Z
- **Tags:** Feature, human-verified:works
- **Members:** @Rainer

## Description

_No description._

## Comments (1)

> **Rainer** — 2026-09-07T21:23:07.981Z
> Current state for planning: cross-board moves exist only for lists — dragging a list header onto a sidebar board row calls `move_list_to_board` (frontend/src/board.rs). Task drag (`PointerDrag::Task`) currently targets `.list` columns within the open board only; there is no sidebar drop target or overlay menu yet.
> 
> The proposed "drag task over sidebar board → overlay listing that board's lists" would be new: a hover/drop state on `.board-row` for tasks plus an overlay picker (the existing `.board-row.list-drop-target` styling is a reference pattern).

