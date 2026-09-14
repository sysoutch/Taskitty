# Task: when exporting board as any type, give additional options in the gui and the api to specify if it should export to 1 board or multiple list files. when using export-markdown through the api, it should export as multiple list.md files by default. also same for the npm script (id=132)

> Exported from Taskitty at `2026-09-14T13:41:22.134Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-11T01:11:22.422Z
- **Due:** 2026-09-15T00:00:00.000Z
- **Tags:** Feature
- **Members:** @Rainer

## Description

Board export should offer a choice between one combined board file and multiple per-list files, in the GUI and the API. The API/CLI export-markdown defaults to multiple list.md files; add an explicit single-file option. Same behavior for the npm script.

## Comments (2)

> **Rainer** — 2026-09-11T17:14:56.701Z
> Plan: add ExportFormat (single|lists) + render_board_lists to model; thread format through query::markdown_export, Tauri command, API endpoint (+ /v1/export/markdown/lists), dev server, frontend ipc + board export menu; CLI/npm default to multiple list files with --format single override.

> **Rainer** — 2026-09-11T17:31:27.323Z
> Cause: Cause: Board export only produced one combined file; the card asked for a choice between one board file and multiple per-list files, with API/CLI defaulting to multiple list.md files.
> Solution: Added ExportFormat (single|lists) + render_board_lists in model/src/markdown.rs; threaded format through query::markdown_export (now returns Vec of filename+markdown), the Tauri command, the API endpoint and dev-server route (both return a files array). GUI board menu offers 'Export markdown (board)' and '(per list)'; per-list downloads are sequenced with a short delay. CLI/npm + PowerShell default to --format lists (one list-<id>.md into --out dir/) with --format single override; list/task scopes stay single-file.
> Findings: Keeping the renderer in the shared model crate guarantees GUI/API/CLI exports stay byte-identical for the same scope+filter. Browsers throttle rapid programmatic downloads, so multi-file GUI export needs a small delay between clicks.

