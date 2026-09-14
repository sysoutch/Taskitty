# Task: Replace sidebar brand text with wordmark image and add sidekitty sticker (id=96)

> Exported from Taskitty at `2026-09-14T17:08:35.565Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-07T22:57:33.428Z
- **Start:** 2026-09-08T01:00:00Z
- **Due:** 2026-09-08T23:59:59Z
- **Tags:** UI review

## Description

Replace the sidebar's 'Taskitty' text (and the small cat logo tile next to it) with frontend/res/taskitty-text.png as a full-width wordmark image, and add frontend/res/sidekitty.png in the empty space at the bottom of the sidebar. Follow the existing include_bytes! + base64 data-URL asset pattern from cat_logo_src() so no static asset pipeline is needed; style via _sidebar.scss and rebuild CSS with npm run css.

## Comments (1)

> **Rainer** — 2026-09-07T23:13:12.608Z
> **Outcome:** Sidebar brand now uses `frontend/res/taskitty-text.png` as a full-width wordmark image; the old cat-logo tile + "Taskitty" text are gone (per user request). `frontend/res/sidekitty.png` sits centered in the sidebar's bottom empty space. Both assets follow the existing compile-time embedding pattern (`include_bytes!` + base64 data URL, like `cat_logo_src()`), so no static asset pipeline is needed and they render under both `trunk serve` and the embedded dist bundle. Also fixed a latent overflow found during verification: `.boards-only`/`.notes-only` are now flex columns (guarded with `:not([hidden])` so view switching still works), which activates `.boards { flex:1; overflow-y:auto }` — the board list scrolls internally and sidekitty is never clipped, even with many boards. Removed the now-unused `.brand-mini` rules from `_rail.scss` and the dead `.sidebar h1` rule (the rail's `brand-mark` cat icon is untouched).
> 
> **Relevant files:**
> - `frontend/src/app.rs` — new `taskitty_wordmark_src()` / `sidekitty_src()` helpers; sidebar brand row replaced with `<img class="brand-wordmark">`; `.sidekitty-foot` added as last child of the sidebar.
> - `frontend/style/scss/layout/_sidebar.scss` — `.brand-wordmark` sizing, `.sidekitty-foot` (margin-top:auto pin), view-wrapper flex rules; removed `.sidebar h1`.
> - `frontend/style/scss/layout/_rail.scss` — dropped unused `.brand-mini` selectors.
> - Rebuilt: `main.css`/`main.min.css`, release wasm + dist, release `taskitty.exe`, CLI clients re-synced into `target/release/`.
> 
> **Verification:** `cargo check -p taskitty-frontend --target wasm32-unknown-unknown` clean (pre-existing warnings only). Full release rebuild passed. Live CDP pass against the release exe (`node .tmp_pw/sidebar-brand.cjs`): no `<h1>` or `.brand-mini` in the sidebar DOM; wordmark 217x73px at top of sidebar; sidekitty bottom edge exactly at the content boundary (882px in a 900px viewport) — fully visible with 10 boards; Notes view switch works and sidekitty stays pinned there too. Evidence: `test-results/desktop-e2e/sidebar-brand/` (3 PNGs + report.json, no browser console events).

