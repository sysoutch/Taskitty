# List: Done (id=38)

> Exported from Taskitty at `2026-09-10T16:30:56.009Z` (no filters applied)

Board: **Progress Reporter** (id=7)

## List: Done (id=38) — board 'Progress Reporter' (id=7)

- [x] **also add "Day" and "Hour" to group options** (id=58) — doing · tags: Very short task · @Rainer
- [x] **show task cover images in progress report tab and roadmap tab, but not in changelog** (id=117) — start 2026-09-10 · due 2026-09-10 · @Rainer
  > Completion note: Cause: The Progress report / Changelog / Roadmap tabs rendered every task as a plain text row or chip, so cards that carry a cover image had no visual identity in these views (the board view already shows covers). Covers are lazy data-URL assets and the Markdown renderer only supports http(s) image URLs, so they cannot be embedded into the generated report text — they need structured UI rendering instead. Solution: Added `cover_attachment_id` to `ReportTask` (model/src/report.rs) and made the re…

