# Task: Replace Board Flow with standalone Flow Chart editor (id=40)

> Exported from Taskitty at `2026-09-14T18:06:33.790Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-03T22:28:50.009Z
- **Tags:** UI review

## Description

Rename the Board Flow surface to Flow Chart and replace its board/task-derived lanes with a standalone visual diagram editor inspired by the URage Tools flowchart-builder: authored nodes, connectors, groups, palette, inspector, pan/zoom, and local document behavior. Verify the released desktop WebView.

## Comments (3)

> **unknown** — 2026-09-03T22:29:00.162Z
> Reference audit complete: the URage builder is a standalone authored document with palette components, groups, editable connectors, selection inspector, pan/zoom, grid, and local persistence. The existing Taskitty view is only a styled projection of board lists and tasks, so this requires a data-model and interaction rewrite rather than another visual-polish pass.

> **unknown** — 2026-09-04T14:34:51.485Z
> Implementation complete: Flow Chart now owns a standalone serialized document with authored components, groups, labeled connectors, inspector editing, connect/select modes, drag positioning, zoom, grid, minimap, duplication/deletion, and localStorage save. The rail label is Flow Chart. WASM compile, SCSS compilation, and the forced packaged release build pass.

> **unknown** — 2026-09-04T14:34:51.781Z
> Finished and verified in the packaged desktop WebView. Changed frontend/src/flowchart.rs, the Flow Chart SCSS layer/import, the rail label in frontend/src/app.rs, the focused desktop scenario in scripts/e2e-desktop.js, and memory-bank/activeContext.md. Runtime proof: 6→7 nodes, 5→6 links, 2 groups retained, renamed node visible, local persistence present, zero board task cards, and zero browser events. Evidence: test-results/desktop-e2e/flow-chart-studio/02-flow-chart-studio.png. Remaining boundary: this pass does not include the reference builder's JSON/SVG/PNG import-export or undo history.

