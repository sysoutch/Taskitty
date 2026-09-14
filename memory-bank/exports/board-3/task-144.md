# Task: board/tasks view: apply the same shell gradient background as the other views (id=144)

> Exported from Taskitty at `2026-09-14T18:06:33.790Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-14T17:56:24.082Z
- **Start:** 2026-09-14T18:00:00Z
- **Due:** 2026-09-14T23:59:59Z
- **Tags:** Improvement, Short task, UI review
- **Members:** @Rainer

## Description

The board/tasks view main area renders a flat var(--shell) background (.board in scss/board/_kanban.scss), while every non-board view gets the shell gradient linear-gradient(180deg, color-mix(in srgb, var(--surface) 42%, var(--shell)) 0, var(--shell) 220px), var(--shell) from the .cal/.ms/.rep/.outlook group rule in scss/views/_visual-polish.scss. Add that same gradient to .board so the board view matches the other views. Keep it background-only (no isolation: isolate): the board contains fixed-position context-menu popovers at z-190 that must stay above sibling surfaces like the status toast (z-60), and isolating .board would flatten them below those siblings. Rebuild CSS (npm run css + npm run dist-css) and verify live in browser mode across themes.

## Comments (1)

> **Rainer** — 2026-09-14T18:05:04.600Z
> Cause: The board/tasks view main area rendered a flat var(--shell) background (base .board rule in scss/board/_kanban.scss), while every non-board view gets the shell gradient from the group rule in scss/views/_visual-polish.scss. Solution: added a dedicated .board { background: linear-gradient(180deg, color-mix(in srgb, var(--surface) 42%, var(--shell)) 0, var(--shell) 220px), var(--shell); } rule in scss/views/_visual-polish.scss right after the existing view group rule (wins over the base .board rule by source order). Deliberately background-only, no isolation: isolate - the board contains fixed-position context-menu popovers at z-index 190 that must stay above sibling overlays such as the status toast (z-60), and a new stacking context would flatten them below those. Rebuilt CSS (npm run css) + copied to dist (npm run dist-css). Verification: live in browser mode at 127.0.0.1:3000 with taskitty-orange light theme - main.board computed background is byte-identical to main.cal: linear-gradient(color(srgb 0.98 0.79 0.56) 0px, rgb(246,161,60) 220px), i.e. surface-42%/shell mix at top resolving to #f6a13c by the 220px mark; dark mode resolves to the derived dark shell as well. Zero console errors (only the pre-existing wasm preload integrity warning). Troubles: none, single CSS-only edit. Findings: the minifier keeps a space inside color-mix(in srgb, var(...)), so grepping for the fully compressed string fails; the base .board rule at main.css line 818 remains and is simply overridden by source order. Todos: desktop shell needs a release rebuild to pick up the new frontend bundle in the installed app (same note as cards 120/126).

