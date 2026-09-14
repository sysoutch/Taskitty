# Task: Refine Flowchart workflow canvas (id=39)

> Exported from Taskitty at `2026-09-14T13:41:22.134Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-03T21:38:03.350Z
- **Tags:** UI review

## Description

Keep the selected board's real stages and cards but separate the fixed summary header from the horizontally scrollable workflow, adding sequence markers, state colors, per-stage completion, and a legend.

## Comments (2)

> **unknown** — 2026-09-03T21:45:30.905Z
> Implemented direction: fixed board-flow summary, horizontally scrollable numbered stages, real task-state colors, per-stage completion, connectors, and persistent legend.

> **unknown** — 2026-09-03T21:46:09.012Z
> Outcome: Flowchart now keeps its summary and legend visible around the scrolling stage canvas, with numbered/color-coded stages and real task-state indicators. Relevant files: frontend/src/flowchart.rs and frontend/style/scss/views/_mindmap.scss plus _visual-polish.scss. Verification: release build and views-deep-composition/05-flowchart.png passed with no browser events.

