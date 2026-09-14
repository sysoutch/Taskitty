# Task: Elevate workspace and notes surfaces (id=33)

> Exported from Taskitty at `2026-09-14T17:08:35.565Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-03T00:20:35.679Z
- **Tags:** UI review

## Description

Continue the screenshot-led Taskitty UI pass by improving Notes and Workspaces: strengthen orientation, make empty/editor states intentional, and make project/workspace management more scannable without changing file-system safety or persistence behavior.

## Comments (1)

> **unknown** — 2026-09-03T18:12:56.773Z
> Outcome: rebuilt Notes as a real three-pane workspace notebook with filterable note cards, focused editor, and live metadata; enhanced Workspace surfaces; added a data-driven Outlook weekly capacity chart. Relevant files: frontend/src/notes.rs, frontend/src/outlook.rs, frontend/style/scss/views/_workspace.scss, frontend/style/scss/views/_visual-polish.scss. Verification: release WASM/CSS/dist and desktop release builds passed; real capture test-results/desktop-e2e/views-rich-structure has browserEvents [].

