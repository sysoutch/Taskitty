# Task: Add wordmark variant setting to Appearance (id=106)

> Exported from Taskitty at `2026-09-13T12:55:19.109Z`.

- **State:** done, doing
- **List:** Done (id=12)
- **Added:** 2026-09-08T22:41:06.880Z
- **Start:** 2026-09-08T22:42:00Z
- **Due:** 2026-09-08T23:59:00Z
- **Tags:** Feature

## Description

Settings to Appearance gains a Wordmark section with Auto/Blue/Yellow/Green options controlling which TASK logo (taskitty-text, taskitty-text2, taskitty-text3) shows in the sidebar on top of any theme. Auto keeps the per-theme default: blue for the warm Taskitty family and the orange variant, green for taskitty-green, yellow everywhere else. Persisted to localStorage as taskitty.wordmark; wires up the previously unused green wordmark asset.

## Comments (1)

> **Rainer** — 2026-09-08T22:50:28.014Z
> Outcome: Settings to Appearance gains a Wordmark section (Auto/Blue/Yellow/Green) controlling which TASK logo shows in the sidebar on top of any theme. Auto keeps the per-theme default — blue for taskitty/taskitty-blue/taskitty-orange, green for taskitty-green, yellow everywhere else; an explicit choice overrides every theme and reverts when Auto is picked again. The choice persists to localStorage as taskitty.wordmark (new AppModel signal + effect mirroring the theme pattern). This wires up the previously unused green wordmark asset res/taskitty-text3.png. Relevant files: frontend/src/app.rs (WORDMARK_OPTIONS, taskitty_wordmark_src(theme, wordmark), AppModel.wordmark, load/persist, sidebar img src, settings section), frontend/style/scss/views/_settings.scss (.wordmark-picker styles), frontend/res/taskitty-text3.png (now tracked). Verification: cargo check wasm EXIT=0; live browser at 127.0.0.1:3000 — auto wordmarks match per theme (verified by data-URL length: orange=blue 1317650, purple=yellow 1055086, green=green 1063258), explicit Green override on the purple theme shows the green logo and Auto reverts to yellow, localStorage stores green then auto after clicks, 0 console errors; screenshot .tmp_pw/verify-orange-settings.png.

