# Task: Paper theme scrollbars still use hardcoded dark colors (id=116)

> Exported from Taskitty at `2026-09-14T14:53:01.879Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-09T16:24:42.038Z
- **Start:** 2026-09-09T16:25:07.000Z
- **Due:** 2026-09-09T19:25:07.000Z
- **Tags:** Bug
- **Members:** @Rainer

## Description

# Paper theme scrollbars still use hardcoded dark colors

User feedback (2026-09-09): "and paper theme still has hardcoded black colors" â€” visible in the board-view screenshot as a near-black vertical scrollbar strip on the right edge while the rest of the UI is light.

Root cause: `frontend/style/scss/base/_foundation.scss` sets global native-scrollbar styling with dark literals for every theme (`scrollbar-color: #66707f #11161b`, webkit track `#11161b`, thumb `#53606e`) â€” correct for the default dark shell, but wrong on light themes. The Taskitty family already overrides this with token-based tinted scrollbars in `_taskitty-surfaces.scss` (`var(--line-strong)` / transparent), but Paper â€” the only other light theme â€” has no override, so it keeps the near-black track/thumb.

Fix: add a paper-scoped scrollbar override to `frontend/style/scss/base/_paper-surfaces.scss` mirroring the Taskitty pattern (transparent track/corner, thumb from `var(--line-strong)` mixed toward white, hover darkened), and mirror it in `frontend/style/runtime-overrides.css` (card 108 gotcha: that file loads after main.min.css and mirrors paper surface rules â€” keep in sync). Rebuild css + dist-css; verify computed scrollbar colors live at 127.0.0.1:3000 with data-theme=paper, plus a quick regression check on the default dark theme.

## Comments (1)

> **Rainer** — 2026-09-09T16:35:25.570Z
> **Outcome:** Paper theme no longer shows near-black native scrollbars. Root cause: `_foundation.scss` sets global scrollbar styling with dark literals (`#11161b` track / `#53606e` thumb) for every theme â€” correct on the default dark shell, but wrong on light themes; the Taskitty family already overrides this with token-based tinted scrollbars in `_taskitty-surfaces.scss`, while Paper (the only other light theme) had no override. Added a paper-scoped pair to `_paper-surfaces.scss`: transparent track/corner, thumb `color-mix(in srgb, var(--muted) 80%, white)` (soft slate â‰ˆ rgb(134,146,158), clearly visible on both white surfaces and the pale shell), hover darkened toward black; mirrored in `frontend/style/runtime-overrides.css` per the card-108 sync gotcha (that file loads after main.min.css and mirrors paper surface rules).
> 
> **Relevant files:** `frontend/style/scss/base/_paper-surfaces.scss`, `frontend/style/runtime-overrides.css`; regenerated `main.css`/`main.min.css` (+ dist) via `npm run css` / `npm run dist-css`. CSS-only change, no Rust/wasm rebuild needed.
> 
> **Verification:** Live at 127.0.0.1:3000 with data-theme=paper: computed `::-webkit-scrollbar-thumb` background = color(srgb .526 .573 .620) (the muted/white mix), track transparent â€” previously the #11161b/#53606e literals; screenshot verify-final-board-paper.png shows the light scrollbar on the board. Regressions: Midnight keeps the dark literals (track rgb(17,22,27)), Taskitty Purple keeps its tinted pair (hover thumb color(srgb .59 .46 .74), transparent track). Desktop shell picks this up on the next release rebuild.

