# Task: Make board & view header text readable on saturated theme shells (id=111)

> Exported from Taskitty at `2026-09-14T18:06:33.790Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-09T09:40:20.649Z
- **Start:** 2026-09-09T09:40:00Z
- **Due:** 2026-09-10T18:00:00Z
- **Tags:** UI review, Improvement
- **Members:** @Rainer

## Description

User report with screenshot: in Taskitty Purple the board title/subtitle and other header text sitting directly on the saturated --shell background still render black/dark-warm and are unreadable. Card 108 tokenization kept dark-warm --text/--muted values, which are correct for cream/white surfaces but not for mid-tone shells (purple #a273f7: subtitle contrast ~1.2:1; title ~4.5:1 and reads as black). Fix: add per-theme --shell-text / --shell-soft tokens in _foundation.scss (light on dark shells, dark warm on bright light shells, white on the violet shell) and use them for every header element rendered directly on --shell: board title + subtitle + star button, calendar/milestones/reports/outlook/notes/workspace/blog heads. Also replace the hardcoded #222830 border under .board-header with the shared line/accent color-mix used by the other view heads. Rebuild CSS (npm run css + dist-css) and verify all 11 themes in fresh Playwright contexts.

## Comments (1)

> **Rainer** — 2026-09-09T09:52:11.386Z
> **Outcome:** Board/view header text sitting directly on the saturated --shell is now theme-aware via two new tokens, --shell-text/--shell-soft. Bright light shells (yellow/cyan/orange/green) keep dark-warm titles but use a stronger secondary tone (#5d5426) instead of the olive --muted that was nearly invisible there (~1.9-2.1:1); Taskitty Purple flips to a white title + 85% white subtitle/star on its mid-tone violet shell (previously black-on-violet with ~1.2:1 subtitle contrast - the reported issue). Dark themes and paper are visually unchanged (tokens default to each theme's --text/--muted). Also replaced the hardcoded #222830 border under .board-header/.outlook-head with the shared line/accent color-mix used by the other view heads, removing the dark seam on light shells. Relevant files: frontend/style/scss/base/_foundation.scss (token block after the theme palettes), board/_kanban.scss (.board-header border, .board-title-row h2, .star-btn, .board-title-block p), views/_reports.scss (cal/ms/rep heads + outlook-head), views/_workspace.scss (ws-head, notes-head), views/_blog.scss (blog-view h2, blog-head p); regenerated main.css/main.min.css and synced dist via npm run css + dist-css. Verification: live at 127.0.0.1:3000 - probed computed colors of board title/subtitle/star across all 11 themes by toggling data-theme on BOTH <html> and .app (the app sets the attribute on both; toggling only one leaves a stale override, which briefly looked like a bug): purple = white/white-85%, yellow/cyan/orange/green = #2d2609/#5d5426, paper = #1f2933/#687786, midnight/ocean/forest unchanged; calendar head in purple verified too. dist main.min.css hash matches style/. Desktop app needs a reload (tauri dev) or rebuild (release exe) to pick up the new CSS.

