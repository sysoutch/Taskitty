# Task: Theme all hardcoded text colors via theme tokens (id=108)

> Exported from Taskitty at `2026-09-13T13:47:03.922Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-09T08:08:16.116Z
- **Start:** 2026-09-08T18:45:00Z
- **Due:** 2026-09-09T22:00:00Z
- **Tags:** UI review
- **Members:** @Rainer

## Description

﻿The 11 themes share CSS tokens (--text/--text-soft/--muted/--danger/--accent) but many components still hardcode literal text colors: kanban count badge, drag grip, card meta, due/overdue badges, context-popover danger item, drag ghost; sidebar board rows + search box; rail buttons; input placeholders; .btn/.att-add hover and danger button; editor chip hover/active, done-note badge; markdown-preview links. On the light shells (Paper + Taskitty family) those literals lose contrast or go invisible (e.g. white text on pale accent tints). Fix: base rules switch to tokens; three legacy dark-chip backgrounds (.btn, .status, .att-add, .board-search) become surface tokens so themed text sits on themed surfaces; .chip.active gains a light-theme override in both _paper-surfaces.scss and the taskitty mixin. Regenerate main.css/main.min.css + dist css.

## Comments (1)

> **Rainer** — 2026-09-09T08:40:58.485Z
> **Outcome:** Replaced hardcoded text colors (and the few fixed surfaces that host themed text) with theme tokens across the frontend, so all 11 themes render readable, theme-aware text. Kanban elements (count badge, drag grip, context-popover danger item, card meta, due/overdue badges, drag ghost, raised surface), controls (.btn / .btn:hover / .btn.danger, input placeholders), editor (chip hover, attachment add button, done-note badge), layout (rail buttons, sidebar search box, board rows) and reports (markdown preview links) now use --text / --text-soft / --muted / --danger / --accent and surface tokens. Added light-theme .chip.active overrides in the Paper and Taskitty surface partials so selected chips keep dark text on pale accent tints instead of white-on-pale.
> 
> **Relevant files:** frontend/style/scss/board/_kanban.scss, components/_controls.scss, components/_editor.scss, layout/_rail.scss, layout/_sidebar.scss, views/_reports.scss, base/_paper-surfaces.scss, base/_taskitty-surfaces.scss; regenerated frontend/style/main.css + main.min.css (npm run css) and synced frontend/dist/style/ (npm run dist-css); fixed the mirrored .drag-ghost rule in frontend/style/runtime-overrides.css plus its dist copy.
> 
> **Verification:** Live Playwright pass at 127.0.0.1:3000 across all 11 themes using fresh browser contexts with HTTP cache disabled: dragGhost / chipActive / statusBg / btnDanger / cardMeta / dueBadge / boardRowUnsel and .btn states all resolve to per-theme token values (e.g. drag ghost #f4f5f7 in Midnight vs #1f2933 in Paper; light shells show dark chip text on pale tints and themed raised surfaces where fixed literals previously produced white-on-pale or dark-box-on-light). Final audit of SCSS + runtime-overrides.css: remaining literal colors are intentional — user-data tag colors (.task-tag), fixed-on-fixed decorative/data-viz palettes (list top-border accents, markdown code chip, settings-private amber badge, metric/flow chart colors, avatars), hover border shades, and the native <option> popup fix in .blog-view select.

