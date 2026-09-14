# Task: Fix shared context menus and compact export actions across Taskitty (id=6)

> Exported from Taskitty at `2026-09-14T17:08:35.565Z`.

- **State:** open
- **List:** High Priority (id=7)
- **Added:** 2026-09-02T18:30:23.895Z
- **Start:** 2026-09-07T08:00:00.000Z
- **Due:** 2026-09-14T17:00:00.000Z
- **Tags:** Bug

## Description

_No description._

## Comments (2)

> **unknown** — 2026-09-02T18:31:22.696Z
> Partial implementation: consolidated board text/HTML export into a compact Export menu; opening a board/list/task menu now closes all other context popovers; right-clicking the lists canvas opens board options. Validation: CSS build and frontend WASM check. Remaining work: move all menu bodies into a root overlay layer and add scoped list/task/workspace export actions.

> **Rainer** — 2026-09-07T21:23:07.972Z
> Progress: board-level Markdown export is now consolidated into the shared board context menu — its Export section offers markdown / text / html, all rendered by the same native renderer as the IPC command, local API route, and CLI (`export-markdown`). Verified via Playwright against the fresh dist (menu presence + downloads) and in the rebuilt release app.
> 
> Current export surfaces:
> - Board context menu → Export section (markdown / text / html)
> - List context menu → "Export as markdown"
> - Card context menu → "Export as markdown"
> 
> Remaining per earlier comment: move all menu bodies into a root overlay layer, and add workspace-scoped export actions.

