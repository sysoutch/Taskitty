# Task: Add single vs per-list markdown export format across GUI, API, CLI and browser server (id=134)

> Exported from Taskitty at `2026-09-13T12:55:19.109Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-11T17:38:12.657Z
- **Tags:** Feature

## Description

Board markdown export now supports two packaging formats: single (one combined board file) and lists (one list-<id>.md per visible list). Threaded through the shared model renderer, Tauri command, API endpoint, dev-server route, GUI board menu, and both CLI scripts. List/task scopes remain single-file.

## Comments (1)

> **Rainer** — 2026-09-11T17:38:26.688Z
> Cause: Cause: Board markdown export only produced one combined file; there was no way to get per-list files through any surface.
> Solution: Added ExportFormat (single|lists) + render_board_lists in model/src/markdown.rs. Threaded format through query::markdown_export (returns Vec of filename+markdown), the Tauri command, the API endpoint and dev-server route (both return a files array). GUI board menu offers 'Export markdown (board)' and '(per list)' with sequenced downloads; CLI/npm + PowerShell default to --format lists (one list-<id>.md into --out dir/) with --format single override. List/task scopes stay single-file.
> Findings: Keeping the renderer in the shared model crate guarantees GUI/API/CLI exports stay byte-identical for the same scope+filter. Browsers throttle rapid programmatic downloads, so multi-file GUI export needs a small delay between clicks.

