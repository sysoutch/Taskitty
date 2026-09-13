# Task: fix hardcoded dark color in task details window (id=119)

> Exported from Taskitty at `2026-09-13T11:55:56.358Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-10T21:03:56.122Z
- **Tags:** Bug
- **Members:** @Rainer

## Description

The task details window still uses hardcoded dark colors that do not adapt to light themes (e.g. Paper). Replace the literals with theme tokens so every surface follows the active theme, mirroring cards 108/116.

## Comments (1)

> **Rainer** — 2026-09-10T21:47:11.981Z
> Cause: TaskEditorOverlay (task details window) had hardcoded dark hex colors in its SCSS, so under light themes the window and inner panels rendered as dark boxes that did not match the active theme.
> Solution: Replaced all editor-scope literals with theme tokens: .editor background/border to var(--surface)/var(--line-strong); inset panels (.comments, .tag-editor, .member-editor, .field-preview, .checklist) to color-mix(in srgb, var(--text) 6%, transparent); rows (.comment, .tag-editor-row, .member-editor-row, .att-row) to 9%; tiles and code blocks (.att-ico, .field-preview code/pre) to 12%; done-note success mix base to transparent; .att-add:hover border to var(--line-strong). Files: frontend/style/scss/components/_editor.scss, frontend/style/scss/board/_kanban.scss. Rebuilt main.css + dist via npm run css / dist-css.
> Troubles: Range reads were flaky on the long SCSS files, so exact line context was pulled with Select-String/Get-Content before editing. Had to keep card 120 filter-menu literals in _editor.scss untouched.
> Findings: Verified live at 127.0.0.1:3000: under taskitty-purple (light) .editor computed background rgb(255,255,255) with purple line-strong border; under forest (dark) .editor background rgb(27,44,32) = forest --surface with green border; panels render as 6 percent text mixes in both. Theme tokens resolve from data-theme on html plus app element.
> Todos: Remaining hardcoded literals outside the editor window (board cards, status-close hover, card-title code) stay for later theme passes; filter menu is card 120.

