# Task: Make Honey theme hardcoded dark chips orange-ish (id=95)

> Exported from Taskitty at `2026-09-14T18:06:33.790Z`.

- **State:** done, doing
- **List:** Done (id=12)
- **Added:** 2026-09-07T22:27:52.570Z
- **Start:** 2026-09-07T22:30:00.000Z
- **Due:** 2026-09-08T02:30:00.000Z
- **Tags:** UI review, Improvement

## Description

User feedback on the new Honey theme (task 94): the remaining hardcoded dark elements still read as black chips against the warm yellow shell. In the reference mockup (artifacts/ui-review/board_taskitty_theme.png) none of these are dark - selected board row is a warm chip with orange left bar, top-bar summary pills are pale yellow, Workflow routing / Bulk list operations are white chips with an orange play marker, and the add-card button is a thin outlined circle. Scope: Honey theme only (Paper keeps its deliberate dark chips). Targets in _honey-surfaces.scss: .board-row selected/hover, .rail-btn active/hover + rail border, .user-avatar border, .board-search, generic .btn + icon-button hovers, .board-summary span pills, .add-card-btn, .workflow-settings summary (orange marker), and warm scrollbars. Verify headless at 1400x900 with data-theme=honey, then rebuild the release desktop binary (CSS-only: npm run css + dist-css + cargo build -p taskitty).

## Comments (1)

> **Rainer** — 2026-09-07T22:45:45.456Z
> **Outcome:** The remaining hardcoded dark elements in the Honey theme now use warm orange-ish surfaces, matching the reference mockup (`artifacts/ui-review/board_taskitty_theme.png`):
> 
> - Selected board row and active rail button: soft orange-tinted chips (18% accent over white) with dark text/icon; the selected row keeps its orange left bar and the active rail icon is deep orange.
> - Top-bar summary pills ("N lists" / "N tasks"): warm yellow chips with dark text instead of black pills.
> - Workflow routing / Bulk list operations: white chips with an orange play marker, like the mockup.
> - Add-card button: outlined circle with an orange "+" (like the mockup) instead of a black square; hover fills solid orange.
> - Generic buttons and icon-button hovers, board search box, status toast, user-avatar border, rail divider and scrollbars all use warm light surfaces instead of near-black literals.
> 
> **Relevant files:** `frontend/style/scss/base/_honey-surfaces.scss` (new Honey-scoped overrides), regenerated `frontend/style/main.css` + `main.min.css`. Committed as 75028fc. Paper and the dark themes are untouched (verified: Paper's active rail chip is still rgb(32, 37, 45)).
> 
> **Verification:** Headless Chromium at 1400x900 against the local browser server with real board data (board "General"): body background rgb(247, 233, 77); selected row / active rail chip = peach color-mix rgb(254, 230, 213) with dark text and orange icon; summary pill #efdf85; add-card button border-radius 50% + orange plus; workflow chip white with ::marker rgb(249, 115, 22); no JS errors; all five theme cards render with Honey active. Release desktop binary rebuilt (CSS-only change: dist CSS updated + `cargo build --release -p taskitty`, 2m23s) — restart the app to see it live.

