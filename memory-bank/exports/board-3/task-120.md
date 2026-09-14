# Task: bug fix hardcoded dark color in filter menu (id=120)

> Exported from Taskitty at `2026-09-14T14:53:01.879Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-10T21:05:14.694Z
- **Start:** 2026-09-11T00:50:00Z
- **Tags:** Bug
- **Members:** @Rainer

## Description

_No description._

## Comments (1)

> **Rainer** — 2026-09-11T01:02:08.429Z
> Cause: The board card-filter popover in `frontend/style/scss/components/_editor.scss` shipped with hardcoded dark hex colors: panel background `#161c23`, chip background `#1d232b`, chip hover border `#4a5560`, and active-chip text `white`. Under light themes the filter panel rendered as a fixed dark box that did not match the active theme — the same class of bug card 119 fixed for the task editor window (the filter literals were deliberately left out of that scope).
> Solution: Tokenized all four literals in `frontend/style/scss/components/_editor.scss`: `.filter-panel` background → `var(--surface)`; `.chip` background → `color-mix(in srgb, var(--text) 6%, transparent)` (same inset pattern card 119 used for editor panels); `.chip:hover` border → `var(--line-strong)`; `.chip.active` text → `var(--text)` (matches other active states such as `.note-item.active`). Rebuilt CSS (`npm run css`) and copied to dist (`npm run dist-css`). Verified live at 127.0.0.1:3000 with taskitty-purple in light mode (panel = white surface, chips = pale purple tint, active chip text readable) and dark mode (panel + chips resolve to the derived dark surface tokens); zero console errors after load.
> Troubles: Two hiccups, both process not code: (1) The first SCSS edit failed twice — two editor calls to the same file in one batch conflicted, and the read tool rendered 4-space indentation where the file actually had 3 spaces (confirmed via base64 dump of the line). Retried sequentially with exact whitespace. (2) Ran `npm run wasm` after `npm run dist-css`, so Trunk's "applying new distribution" rewrote dist/ and wiped the copied static CSS → 404s on first page load. Fixed by re-running `npm run dist-css`; the package.json chain already orders wasm before dist-css, I just didn't follow it this time.
> Findings: Chip appearance in themed modes is actually driven by higher-specificity theme rules, not the base `.chip`: per-theme light tints (`:root[data-theme="X"] .chip { background: rgb(...) }` in the surface files) and `:root[data-dark] .chip { background: var(--surface) }` (in `_dark-mode.scss`, mirrored at line 172 of runtime-overrides.css). The base rule is therefore a fallback for unthemed contexts. Dark-mode filter chips are intentionally flat against the panel (surface on surface, border-only separation). Also spotted a malformed selector in runtime-overrides.css — `:root[data-theme="taskitty"].btn.quiet` (missing space before `.btn`) — which never matches; harmless because main.min.css carries the correct version.
> Todos: Desktop shell needs a release rebuild to pick up the new frontend bundle (same note as card 126). Optional polish: dark-mode filter chips sit flat against the panel (surface on surface); if that ever looks too subtle, give `:root[data-dark] .chip` a raised tone like `color-mix(in srgb, var(--text) 6%, transparent)` — but that rule is shared by every chip usage (tag editor etc.), so it's a design decision, not a bug.

