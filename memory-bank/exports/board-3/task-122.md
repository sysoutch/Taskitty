# Task: ctrl+v to paste image should allow multiple images for preview and attachment instead of replacing the old one (id=122)

> Exported from Taskitty at `2026-09-13T11:55:56.358Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-10T21:11:54.800Z
- **Start:** 2026-09-11T01:08:27Z
- **Tags:** Bug
- **Members:** @Rainer

## Description

_No description._

## Comments (1)

> **Rainer** — 2026-09-11T02:10:28.520Z
> Cause: Pasting a second image into quick-add or the task editor replaced the first attachment instead of accumulating on the card. Root cause: the Unity DDL made `card_id` the PRIMARY KEY of `card_attachment`, so SQLite enforced at most one link row per card, and `mutate::add_attachment` was written with replace semantics (it deleted existing links before inserting).
> Solution: Schema: `card_attachment` now has its own `id INTEGER PRIMARY KEY AUTOINCREMENT`; `card_id` is a plain column, so several rows per card are allowed (src-tauri/src/schema.rs). SQLite cannot change a PK in place, so db.rs gained `migrate_card_attachments`, which rebuilds the table on startup for existing databases (create new -> copy rows -> drop old -> rename).
> 
> Backend: `mutate::add_attachment` appends instead of replacing; doc comments updated in mutate.rs/query.rs. The backend test was rewritten to assert append + per-attachment removal — full workspace suite green (30 tests).
> 
> Quick-add (frontend/src/app.rs, board.rs): `draft_images` is now `HashMap<i64, Vec<String>>`; the paste handler stages every image file on the clipboard (`pasted_image_files()` returns all files, not just the first); the footer renders a `.draft-images` row of thumbnails with per-image remove buttons; both submit paths (Enter and "+") pass the full vec to `add_task_flow`, which attaches each staged image.
> 
> Editor (frontend/src/editor.rs): the paste handler passes every file through `paste_images_flow`; existing attachments are kept.
> 
> Naming: new helper `pasted_image_name_seq()` gives same-second batches distinct `-N` suffixes (e.g. pasted-image-<ts>-1.png / -2.png) so multi-pastes never collide.
> 
> CSS (_kanban.scss, mirrored in runtime-overrides.css): `.draft-images` is a flex row with wrap and 8px gap; thumbnails are `flex: 0 1 96px` (min-width 56px); a lone preview keeps the full-width cover via `:only-child`.
> Troubles: The card-108 CSS sync gotcha bit again: I updated `_kanban.scss` but forgot to mirror the change into `runtime-overrides.css`, whose stale card-89 rule (`.draft-image-preview { flex: 1 1 100% }`) stacked the thumbnails vertically at full width. The first CDP verification run caught it (both boxes were 266px wide, same x); I fixed the mirror and rebuilt the release binary.
> 
> Three timing races in the e2e script had to be handled:
> 1. The status toast is set AFTER the attachment loop and auto-hides after 6s — waiting for it only after the card appeared missed it entirely; the capture promise must be armed BEFORE pressing Enter.
> 2. Columns are virtualized (only a window of cards renders), so a freshly appended tail card does not appear in the DOM until scrolled into view; the script scrolls the column's `.cards` scroller to the bottom and retries.
> 3. Every attach/remove flow reopens the editor, which rebuilds the modal with the Attachments foldout CLOSED again (rows lazy-load on open); the script must reopen the foldout before counting rows.
> Findings: Verified end-to-end against the RELEASE desktop app via CDP (WebView2 `--remote-debugging-port=9333`, launched in the foreground): 11/11 checks passed — bundle carries the card-122 CSS; quick-add stages both pasted images; thumbnails sit side by side at 96px each with an 8px gap; a second paste accumulates to 3 staged; per-thumbnail remove drops only that image; submit reports "Card added with 2 images"; the new card renders in the column; the editor shows both attachments with distinct `-1`/`-2` names; pasting two more into the editor accumulates to 4 rows; removing one attachment keeps the other 3. The database confirms `card_attachment` join rows plus `attachment` BLOBs per card.
> 
> Lesson: CDP against a live WebView2 works reliably when the release binary is launched in the foreground with `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333` set before spawn, and the script must never call `browser.close()` (it kills the user's session).
> Todos: Browser-mode dev (served at :3000) still has no `/browser-api` branch for `add_attachment` in frontend/src/ipc.rs, so paste-attachments only work through Tauri desktop IPC. This gap predates this card (it dates from the original single-image paste work). Optional follow-up: add a browser-mode branch mirroring the other attachment commands so plain-browser dev can exercise attachments too.

