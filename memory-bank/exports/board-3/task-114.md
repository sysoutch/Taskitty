# Task: Fix and polish Settings preset color swatches (accent + header text) (id=114)

> Exported from Taskitty at `2026-09-13T11:55:56.358Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-09T16:06:33.674Z
- **Start:** 2026-09-09T08:00:00Z
- **Due:** 2026-09-09T23:59:00Z
- **Tags:** UI review, Bug

## Description

User feedback after card 112: the preset color buttons in Settings → Appearance (Accent color + Header text) 'are not nice yet' — they rendered as tiny flat 16×6px bars instead of round chips. Root cause: both preset <button> elements in app.rs carried only a dynamic class:active= binding with no static class, so .accent-swatch never applied and the buttons fell back to the global button reset. Fix: add class=accent-swatch to both preset buttons (same static+dynamic pattern as chips/theme cards) and polish the SCSS — 28px circles, theme-aware hairline border (old white-18% border invisible on light surfaces), subtle inset highlight for chip depth, hover lift with soft shadow, active ring in theme text color (a currentColor ring would vanish for the white header-text preset on light themes), focus-visible support.

## Comments (1)

> **Rainer** — 2026-09-09T16:07:21.104Z
> **Outcome:** The preset swatch buttons in Settings → Appearance (Accent color + Header text) now render as proper round color chips instead of unstyled 16×6px bars. Root cause was a missing static `class="accent-swatch"` on both preset `<button>` elements — only the dynamic `class:active=` binding existed, so no base class ever applied and the buttons fell back to the global button reset (verified live: computed className was empty). Added the static class to both pickers using the same static+dynamic pattern already used by chips/theme cards/wordmark options. SCSS polish in `_settings.scss`: 28px circles, theme-aware hairline border via `color-mix(var(--text) 16%)` (the old white-18% border was invisible on light surfaces and the white header-text preset would have vanished), subtle inset highlight/shadow for chip depth, hover lift with soft shadow, active state = surface-gap ring in theme text color at 80% + scale(1.05) — a `currentColor` ring (previous design) would be invisible for the white preset on light themes — plus `:focus-visible` support.
> 
> **Relevant files:** `frontend/src/app.rs` (two preset buttons gain `class="accent-swatch"`), `frontend/style/scss/views/_settings.scss` (`.accent-swatch` base/hover/active/focus-visible rules).
> 
> **Verification:** Rebuilt with `npm run css` → `npm run wasm` (Rust compiled clean, trunk applied new distribution) → `npm run dist-css`. Live at http://127.0.0.1:3000 in Settings → Appearance: all 12 swatches compute to 28×28 with border-radius 50% and the theme hairline; clicking a preset applies `.accent-swatch.active` with the ring + scale (computed box-shadow confirmed), selection persists per theme, then restored to Default so no user setting was left changed. 0 console errors. Desktop shell needs a release rebuild (`npm run build`) to pick this up — browser preview only.

