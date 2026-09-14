# Task: in sidebar, when board isnt hovered, it should cut at the end of the div (id=87)

> Exported from Taskitty at `2026-09-14T17:08:35.565Z`.

- **State:** done, doing
- **List:** Done (id=12)
- **Added:** 2026-09-07T15:25:07.400Z
- **Tags:** Bug
- **Members:** @Rainer

## Description

_No description._

## Comments (2)

> **Rainer** — 2026-09-07T21:23:07.977Z
> Verified in the current release build (fresh dist, headless browser at 1400x900) — not reproducible:
> 
> - Created a test board with an 80-char name ("OverflowTestBoard With A Very Long Name That Should Definitely Exceed The Sidebar Width").
> - Measured `.board-row` / `.row-name` in both idle and hover states: the name truncates with ellipsis well inside the sidebar edge; no element overflows past the row or the sidebar boundary.
> - DOM check: exactly one visible set of board rows, all inside the sidebar's `.boards` container (the second `.boards` node is the hidden notes-view section). No stray or duplicate rows rendered over the board area in idle or hover states.
> - The earlier screenshot showing board-row-like entries over the Doing column does not reproduce in this build; it was likely a stale artifact from an older build (possibly related to the context-menu positioning work on task 6).
> 
> Note: idle rows reserve space for the hidden rename/delete/settings buttons, so long names truncate before the row's right edge even when no icons are visible. If that reserved gap is what you meant by "cut at the end of the div", reopen and I'll make the name use the full width while not hovered.
> 
> Test board deleted after verification; temporary dev server on port 3000 stopped.

> **Rainer** — 2026-09-07T21:38:58.890Z
> Fixed — idle board rows no longer reserve space for the hidden action buttons.
> 
> Change: `.board-row:not(:hover):not(.selected) .icon-btn { display: none }` in `frontend/style/scss/components/_controls.scss`. The rename/delete/settings buttons are now fully out of the layout while a row is neither hovered nor selected, so `.row-name` (flex:1 + ellipsis) extends to the actual edge of the row and only truncates there. On hover — or while selected — the buttons reappear and the name truncates earlier, matching the behavior you confirmed as fine in your first screenshot.
> 
> Verified against a fresh build (headless browser, 80-char test board name):
> - idle: name right edge == row inner right edge (reserved gap = 0px), all three buttons `display:none`
> - hover: buttons visible (opacity 1), name truncates ~98px earlier to make room for them
> - selected + not hovered: buttons stay visible, early truncation retained
> 
> Test board deleted; temporary dev server stopped. Screenshots attached (idle / hover).

