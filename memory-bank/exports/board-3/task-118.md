# Task: in sidebar, drag boards to reposition (id=118)

> Exported from Taskitty at `2026-09-14T17:08:35.565Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-10T12:30:43.338Z
- **Start:** 2026-09-10T15:47:33Z
- **Due:** 2026-09-12T03:47:33Z
- **Tags:** Feature
- **Members:** @Rainer

## Description

_No description._

## Comments (2)

> **Rainer** — 2026-09-10T15:47:34.225Z
> Work started - drag and drop board entries in the sidebar to reorder them.

> **Rainer** — 2026-09-10T20:52:50.495Z
> Cause: The sidebar board list was fixed at creation order — there was no way to arrange boards in a user-preferred order, while lists and cards already supported reordering elsewhere in the app.
> Solution: Backend (src-tauri): `board.position INTEGER DEFAULT 0` added additively in schema.rs; the legacy migration backfills position from existing row order so current layouts are preserved; board list/report queries now ORDER BY position, rowid (query.rs). New `mutate::move_board(conn, board_id, before_board_id)` densely renumbers positions on every move and treats a self-drop as a no-op. Exposed through the Tauri command plus browser API endpoint `POST /browser-api/boards/{id}/move` with `{before_board_id}` returning JSON null (lib.rs, server/src/main.rs) to match the frontend's `browser_post::<()>()`.
> Frontend: `ipc::move_board` supports both Tauri invoke and the browser POST; `PointerDrag::Board(i64)` was integrated into the existing pointer-based drag system — a `.board-drag-handle` grip on each sidebar row, 8px promotion threshold, ghost via the DragGhost board branch, and drop resolution by vertical midpoint (top half inserts before the target row; bottom half resolves the successor and inserts after it); dropping in the empty `.boards` area or on `.new-board` appends to the end.
> Styling: `.board-drag-handle` and `.board-row.board-reorder-target` live in frontend/style/scss/layout/_sidebar.scss; CSS rebuilt with `npm run css` + `dist-css`.
> Troubles: Playwright's automated drags intermittently "failed" — the root cause was concurrent manual use of the app (shared pointer state plus re-renders mid-test), not an app bug; temporary console.log instrumentation in a debug WASM build confirmed the grip pointerdown → promotion → cancel flow is healthy. The instrumentation was removed and the bundle rebuilt clean before final verification.
> `.new-board` overlaps the bottom edge of the last row when rows overflow the scroller (16px), so drops there were silently no-ops — fixed by accepting `.boards, .new-board` as append-to-end targets in `pointer_drag_finish`.
> Trunk rebuilds wipe dist/ assets that are copied separately (`main.min.css`), causing a 404 until `npm run css && npm run dist-css` is re-run after each wasm build.
> Findings: Workspace `cargo check` clean and the full workspace test suite passes, including the backend tests for `move_board` reordering (dense renumbering, self-drop no-op) and the legacy position migration.
> Live browser verification at http://127.0.0.1:3000 (Axum dev server, debug WASM): every board row shows its grip handle; a top-half drop inserts before the target ("Board moved" status); a bottom-half drop inserts after via successor resolution; append-to-end was verified by dropping onto `.new-board` with a full 10-board sidebar — the dragged board moved to the end and the order persisted across a page reload; self-drop is a no-op (no highlight, no reorder); the ghost plus dashed `.board-reorder-target` outline are visible mid-drag; the network log shows a successful `POST /browser-api/boards/{id}/move` for every move; zero console errors during all drags (only the pre-existing benign Chromium SRI preload warning).
> Dense renumbering holds after multiple moves: positions stay contiguous 0..n-1, confirmed by the backend tests and by stable ordering across reloads.
> Todos: Existing list/card DnD in browser mode remains desktop-only (`move_list`/`move_task` have no `/browser-api` fallback) — pre-existing gap, out of scope for this card.
> Other: The sidebar order was restored to the user's original layout after verification (Milestones back on top).

