# Task: Add dark mode toggle derived from light themes; remove legacy midnight/forest/ocean and -blue variants (id=126)

> Exported from Taskitty at `2026-09-14T18:06:33.790Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-10T21:51:00.624Z
- **Start:** 2026-09-10T21:51:00Z
- **Due:** 2026-09-11T23:59:00Z
- **Tags:** Feature
- **Members:** @Rainer

## Description

Dark mode for the light theme family, plus legacy theme cleanup.

- Title-bar dark-mode toggle next to the theme selector; every dark palette is derived from the active light theme's `--hue` / `--accent` tokens via `color-mix()` — no separate stored dark palettes.
- New `base/_dark-mode.scss` with per-theme component surfaces, and a mirrored `:root[data-dark]` token-derivation block in `runtime-overrides.css` (which loads after the compiled CSS, so without it the light tokens win on equal specificity).
- Retired legacy standalone themes midnight / ocean / forest and the `-blue` accent variants (`taskitty-blue`, `taskitty2-blue`): accent is now a separate per-theme setting in Settings → Appearance.
- `normalize_saved_theme()` in app.rs migrates old saved values at startup: legacy dark themes map to their base light theme with dark mode ON; `-blue` variants map to the base theme carrying an accent override (custom overrides included), and storage keys are rewritten.
- Paw tiles regenerated for the six remaining light themes (`scripts/build-paw-tile.js`).

## Comments (2)

> **Rainer** — 2026-09-11T00:22:29.015Z
> Implementation complete and verified end-to-end:
> - Dark toggle in the title bar; all six light themes derive distinct dark palettes from their hue/accent (verified live at :3000 with taskitty.dark=1 — shell/surface tokens resolve to per-theme tints, body text rgb(242,244,248)).
> - Legacy migration verified: saved taskitty-blue -> taskitty + inline --accent #1678f9 (override persisted under the new key); honey2-blue -> taskitty2 + #ffe600; ocean -> taskitty + dark ON + #1678f9; a custom accent override carried across the rename.
> - runtime-overrides.css now carries a single :root[data-dark] token block with var() fallbacks (covers older main.css builds); retired theme blocks removed from SCSS, compiled CSS, and overrides.
> - npm run check clean (workspace + wasm target); 0 console errors in all scenarios; source/dist hashes match.

> **Rainer** — 2026-09-11T00:22:29.314Z
> Cause: Dark mode was missing for the light Taskitty family: paper+dark rendered with stale light surface values because runtime-overrides.css loads after the compiled CSS and its light :root tokens won over the derived :root[data-dark] values at equal specificity. Legacy standalone themes (midnight/ocean/forest) and the -blue accent variants also needed retiring now that dark palettes are derived and accent is a separate per-theme setting.
> Solution: Added the title-bar dark toggle and base/_dark-mode.scss, which derives every dark token from the active theme's --hue/--accent via color-mix(); mirrored a single :root[data-dark] derivation block (with var() fallbacks for older main.css builds) at the end of runtime-overrides.css. Removed midnight/ocean/forest and taskitty-blue/taskitty2-blue from _foundation.scss, _taskitty-surfaces.scss, the _settings.scss previews, build-paw-tile.js, and README; theme_default_accent() in app.rs now returns per-theme defaults matching the SCSS tokens, and normalize_saved_theme() migrates old saved values (legacy dark themes -> base light theme + dark ON; -blue variants -> base theme with the accent override carried into taskitty.accent-overrides under the new key).
> Troubles: Running npm run css and npm run dist-css in parallel produced a stale dist copy — they must run sequentially. A first-pass cleanup script's regex (taskitty(?:-2)?-blue) missed taskitty2-blue because there is no hyphen before the "2", requiring a second pass over runtime-overrides.css. PowerShell console output mangles UTF-8 em-dashes in file dumps, which made byte-exact verification of CSS comments awkward.
> Findings: CSS load order beats specificity intuition here: an equal-specificity :root[data-dark] rule loses to later light-theme declarations regardless of the attribute, so any token layer loaded after compiled CSS must re-declare the dark derivation. Verified live at 127.0.0.1:3000 across all six themes with taskitty.dark=1 (each derives a distinct per-hue shell/surface palette; body text rgb(242,244,248)) and four migration scenarios (taskitty-blue -> taskitty + #1678f9 inline accent persisted under the new key; honey2-blue -> taskitty2 + #ffe600; ocean -> taskitty + dark ON + #1678f9; custom override carried across the rename). Source/dist hashes match for main.min.css and runtime-overrides.css; npm run check clean for workspace + wasm target; 0 console errors in every scenario (only the pre-existing Chromium preload-integrity warning remains); settings picker shows exactly six themes.
> Todos: Desktop shell needs a release rebuild to pick up the new frontend bundle. Card 120 (hardcoded dark colors in the filter menu) still carries literals that could later move onto the derived dark tokens.

