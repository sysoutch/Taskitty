# Task: use more stylized fonts:
https://fonts.google.com/specimen/Luckiest+Guy?preview.script=Latn
https://fonts.google.com/specimen/Quicksand?preview.script=Latn (id=104)

> Exported from Taskitty at `2026-09-14T13:41:22.134Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-08T22:33:35.470Z

## Description

_No description._

## Comments (1)

> **Rainer** — 2026-09-08T23:14:13.805Z
> Outcome: bundled both Google Fonts from the card into the app as Taskitty's typography — Quicksand (variable, weights 300-700) is now the UI face for all body text, replacing the old Inter/system stack; Luckiest Guy is the display face on prominent headings: board title, kanban column titles, calendar month header, milestones/reports/notes headers and the settings dialog title. Fonts are bundled offline (no CDN): woff2 files live in frontend/res/fonts (latin subset only), scripts/build-fonts.js inlines them as base64 data URIs into generated partial frontend/style/scss/base/_fonts.scss — same compile-time embedding pattern as the wordmarks and paw tile — and runs before every sass compile via scripts/build-css.js, so main.css/main.min.css always carry a fresh copy.
> 
> Relevant files: frontend/res/fonts/quicksand-latin-wght.woff2 + luckiest-guy-latin-400.woff2 (new), scripts/build-fonts.js (new generator), scripts/build-css.js (wires buildFonts()), frontend/style/scss/main.scss (@use base/fonts first), frontend/style/scss/base/_fonts.scss (generated @font-face rules), frontend/style/scss/base/_foundation.scss (body font stack -> Quicksand; $font-display + grouped heading selectors -> Luckiest Guy), regenerated main.css/main.min.css (+ dist).
> 
> Verification: npm run css + dist-css clean. Live browser at 127.0.0.1:3000 — document.fonts.check() true for both families (loaded from the bundled data URIs, no network needed); computed font-family confirmed on body (Quicksand) and on .board-title-row h2 / .list-head .row-name / .settings-head h2 / .cal-head h2 (all Luckiest Guy stack). Visually verified board view, settings dialog and calendar month header; 0 console errors. Screenshots: .tmp_pw/fonts-board-default.png, .tmp_pw/fonts-settings.png, .tmp_pw/fonts-calendar.png.

