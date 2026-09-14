# Task: Add Taskitty Orange, Purple and Green themes (id=105)

> Exported from Taskitty at `2026-09-14T14:53:01.879Z`.

- **State:** done, doing
- **List:** Done (id=12)
- **Added:** 2026-09-08T22:41:06.815Z
- **Start:** 2026-09-08T22:41:47Z
- **Due:** 2026-09-08T23:59:00Z
- **Tags:** Feature

## Description

Three new Taskitty family themes with their own shell hues: taskitty-orange (orange shell, blue accent), taskitty-purple (violet shell, yellow accent), taskitty-green (green shell, brand orange accent). Each keeps the family cream rail/sidebar, white cards and dark warm text. SCSS palette in _foundation.scss, surface tints via the shared mixin in _taskitty-surfaces.scss, settings preview swatches in _settings.scss, selectable from THEME_OPTIONS (title bar + Settings grid) and added to LIGHT_THEMES so they get the dark -light-theme paw tile.

## Comments (1)

> **Rainer** — 2026-09-08T22:50:27.880Z
> Outcome: three new Taskitty family themes selectable from the title-bar select and Settings grid. taskitty-orange (#f6a13c shell, blue #1678f9 accent), taskitty-purple (#a273f7 shell, yellow #ffe600 accent), taskitty-green (#4cd97a shell, brand orange #f97316 accent); each keeps the family cream rail/sidebar, white cards and shared dark warm text. All 11 themes now in THEME_OPTIONS; new palettes in _foundation.scss, surface tints via the existing taskitty-light-surfaces mixin in _taskitty-surfaces.scss, preview swatches + card copy in _settings.scss/app.rs, and LIGHT_THEMES in build-paw-tile.js so they get the dark -light-theme paw tile. Relevant files: frontend/style/scss/base/_foundation.scss, frontend/style/scss/base/_taskitty-surfaces.scss, frontend/style/scss/views/_settings.scss, frontend/src/app.rs, scripts/build-paw-tile.js, regenerated _paw-background.scss + main.css/main.min.css (+dist). Verification: cargo check wasm EXIT=0; npm run css + dist-css clean; live browser at 127.0.0.1:3000 — all 11 themes switch via both pickers with data-theme following, paw tile swaps between dark-shell and light-theme tiles (verified by computed background-image), 0 console errors; screenshots .tmp_pw/verify-theme-{orange,purple,green}.png.

