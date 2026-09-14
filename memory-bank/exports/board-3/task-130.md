# Task: Finishing comment created via API is not marked green in the comments view (id=130)

> Exported from Taskitty at `2026-09-14T18:06:33.790Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-11T00:35:06.669Z
- **Start:** 2026-09-11T09:00:00Z
- **Due:** 2026-09-12T23:59:00Z
- **Tags:** Bug
- **Members:** @Rainer

## Description

Completion notes are detected by convention (card 12): the latest comment at/after done_datetime is 'the' completion note, and it is highlighted green in board cards, editor activity, and the comments surface. When the finishing/reflection comment is created through the API (taskitty CLI eflections), it does not get marked green in the comments view, while UI-created ones do. Find why the detection misses API-created comments and fix it so all surfaces agree.

## Comments (3)

> **Rainer** — 2026-09-11T16:38:48.968Z
> Root cause found: the convention (latest comment at/after done_datetime) only matches the UI flow where done is stamped before the note. The CLI workflow writes reflections BEFORE done, so the note predates done_datetime and is never highlighted. Verified in live DB: all 59 pre-done-only cards have gaps of 0.1-89s between last comment and done. Fix: fallback to latest pre-done comment when no post-done comment exists (model + report SQL kept in sync).

> **Rainer** — 2026-09-11T16:55:03.733Z
> Fix implemented + verified. Task::completion_note (model/src/task.rs) now falls back to the latest pre-done comment when no post-done comment exists; get_report_tasks SQL (src-tauri/src/query.rs) mirrors it via COALESCE guarded on done_datetime NOT NULL, with id tie-breaks added for determinism. 5 new tests (4 model + 1 report query), full workspace suite green. Live: rebuilt release taskitty-api, export-markdown now shows Completion notes for cards 118/119/120/122/126 (pre-done reflections); memory-bank board-3.md re-exported with 67 note lines. UI verified in browser mode (:3000, rebuilt wasm+css): card 122 comments surface renders article.comment.done-note with the green Completion note badge and tint; board card shows its Completion note line too.

> **Rainer** — 2026-09-11T16:58:03.835Z
> Cause: The completion-note convention (latest comment at/after done_datetime) only matched the UI flow, where a card is marked done before its note is written. Finishing comments created through the API/CLI are written just before `done`, so they predate done_datetime and were never highlighted green in any surface — board cards, editor activity, the comments view, Markdown exports, or Progress Reports.
> Solution: Task::completion_note (model/src/task.rs) now falls back to the latest pre-done comment when no post-done comment exists, so both creation orders resolve to a note. get_report_tasks (src-tauri/src/query.rs) mirrors it with a COALESCE of the two subqueries guarded on done_datetime NOT NULL, plus id tie-breaks for determinism. Doc comments updated in model/report.rs and the three frontend surfaces; 5 new tests cover post-done preference, pre-done fallback, no-done-datetime guard, empty comments, and the report SQL end-to-end.
> Troubles: A shared typed closure for the max_by comparator hit E0631 (max_by over an iterator of &Comment expects &&Comment args); inlining the comparator in both calls fixed it. First browser-mode verification 404'd on all CSS because npm run dist-css was skipped after the trunk build — running it restored the assets.
> Findings: Verified end-to-end: cargo test --workspace green (exit 0, incl. 4 new model tests + 1 report-query test). Rebuilt release taskitty-api and confirmed via export-markdown that cards 118/119/120/122/126 now carry Completion notes in list-scope Markdown; memory-bank board-3.md re-exported with 67 note lines (was ~13). UI verified in browser mode on :3000 with rebuilt wasm+css: card 122's comments surface renders article.comment.done-note with the green "Completion note" badge and tint, and its board card shows the Completion note line. Committed as 386c075 and pushed to origin/main.
> Todos: The desktop release binary (taskitty.exe) still carries the old convention until the next release build. Legacy cards whose last comment predates done by a long time will now show that comment as their completion note — acceptable for current data (all observed gaps are under 90s); revisit with a time window only if it ever misfires on older workspaces.

