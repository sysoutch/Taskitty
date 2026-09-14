# Task: search tasks in board and lists (id=124)

> Exported from Taskitty at `2026-09-14T18:06:33.790Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-10T21:29:36.509Z
- **Start:** 2026-09-11T08:00:00.000Z
- **Due:** 2026-09-15T17:00:00.000Z
- **Tags:** Feature

## Description

Search tasks across the board: match on task name, description, checklists, comments and tags. Show a checkbox for each field so the user can choose which fields to search.

## Comments (2)

> **Rainer** — 2026-09-11T17:53:18.997Z
> Implemented board text search (card 124). Added SearchFields enum + search_query/search_fields to the shared CardFilter in model/src/filter.rs, wired into matches()/active_count()/describe(). GUI filter panel now has a Text search section with an input and 5 field checkboxes. Verified live: typing filters cards, field-scoping works, and exports reflect the active search filter (header shows 'filters: search=...'). All workspace tests pass; wasm + native compile clean.

> **Rainer** — 2026-09-11T17:53:38.271Z
> Cause: There was no way to find a task by its text content — only id-based filters (tags/members/milestones/versions/due) existed.
> Solution: Added SearchFields enum (name|description|checklists|comments|tags) + search_query/search_fields fields to the shared CardFilter in model/src/filter.rs, wired into matches() (case-insensitive substring over enabled fields; empty field selection = all), active_count(), and describe(). GUI filter panel gained a Text search section: an input plus 5 toggle chips. Because the filter lives in the shared model crate, the same search flows through the Tauri command, API endpoint, dev-server route and CLI exports for free — verified the export header now reports filters: search=... in ....
> Findings: Keeping search matching in CardFilter::matches (not a separate code path) guarantees GUI filtering and Markdown exports stay byte-identical. An empty field selection meaning search everything keeps the default UX simple while still letting users narrow to specific fields.

