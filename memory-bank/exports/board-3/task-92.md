# Task: Export board/list/task as Markdown with GUI filters (board view, API, CLI) (id=92)

> Exported from Taskitty at `2026-09-13T13:47:03.922Z`.

- **State:** done, doing
- **List:** Done (id=12)
- **Added:** 2026-09-07T18:34:45.737Z
- **Start:** 2026-09-07T18:35:00.000Z
- **Due:** 2026-09-08T18:34:00.000Z
- **Tags:** Feature, Automation API

## Description

User request: in board view, export board/list/task as Markdown using the filters we already have from the GUI (CardFilter: tag/member/milestone/version any-of chips, due quick-filter all/overdue/today, hidden cards & lists toggle), and expose the same through the local API so agents can consume it.

Design: move CardFilter/DueMode into taskitty-model (single source of truth for filter semantics); new model::markdown pure renderers for board/list/task scope; query::export_markdown loads the full board graph natively (GUI state is lazy-loaded, so exports must not come from wasm memory); Tauri command export_markdown + API route POST /v1/export/markdown; GUI: Export popover gains "Export markdown" (whole board with active filter), list context menu gains "Export list as markdown", task context menu gains "Export task as markdown"; CLI clients (taskitty-launcher.cjs + taskitty.ps1) gain an export-markdown action with --list/--task/--out and all filter flags.

Verification: cargo test --workspace, wasm32 check, release rebuild, live API/CLI run writing into memory-bank/exports/, GUI spot-check via CDP.

## Comments (2)

> **Rainer** — 2026-09-07T20:26:54.471Z
> **Outcome:** Native board/list/task Markdown export now works across all surfaces, sharing one implementation with identical filter semantics.
> 
> - `taskitty-model`: `filter.rs` (CardFilter/DueMode/FilterSection + matching + describe) and `markdown.rs` (pure render_board/render_list/render_task; header carries timestamp + active-filter summary; hidden lists/cards skipped when hide_hidden is set).
> - `src-tauri/src/lib.rs`: Tauri command `export_markdown` → `query::markdown_export` over the full native board graph (never the lazy-loaded UI state).
> - `src-tauri/src/api.rs`: `POST /v1/export/markdown` with `{board_id, scope: board|list|task, list_id?, task_id?, filter?}`.
> - GUI: "Export markdown" in the board Export popover (whole board with active filters), "Export list as markdown" in the list context menu, "Export task as markdown" in the card context menu — all deliver via a shared `download_text_file` helper.
> - CLI: `export-markdown` action in both `taskitty-launcher.cjs` and `taskitty.ps1`, with scope/list/task/out flags plus GUI-equivalent filter flags (--tags/--members/--milestones/--versions/--due/--hide-hidden). Also fixed a pre-existing parse-breaking multi-label switch clause in taskitty.ps1 ("start-date", "due-date") that made the whole script unparseable.
> 
> **Relevant files:** model/src/{filter,markdown,lib}.rs, model/Cargo.toml, src-tauri/src/{lib.rs,api.rs}, frontend/src/board.rs (+ related UI/filter state), scripts/taskitty/{taskitty-launcher.cjs,taskitty.ps1}, .ai/skills/taskitty/SKILL.md.
> 
> **Verification:** cargo test --workspace (model 18, frontend 46, lib 27 — all pass); wasm32 check clean; release API rebuild + live run: board/list/task exports written into memory-bank/exports/, tag filter (tags=[145]) and due=overdue verified in output including no-match notes for empty lists; both CLI clients exercised against the running API. The Tauri command shares the exact `query::markdown_export` path that was live-verified via the API route, but a rebuilt desktop app was not clicked through (CDP spot-check pending manual confirmation).

> **Rainer** — 2026-09-07T20:51:48.412Z
> **Follow-up (UI):** Board export options moved out of the standalone "Export" popover into the shared board context menu ("…" → Export section): "Export markdown" (native full-graph render honouring the active filter), "Export text", and "Export HTML". Removed the `.board-export` details element and its CSS; added close-on-click to the board menu for consistency with the list/card menus. Verified in a real browser via Playwright: all three items present under the Export section label, downloads fire (`taskitty-board-3.md`, `taskitty-board.md`) with correct content, and the menu closes after the action.

