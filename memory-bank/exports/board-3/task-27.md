# Task: Unify non-board Taskitty visual language (id=27)

> Exported from Taskitty at `2026-09-14T13:41:22.134Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-02T23:44:45.684Z
- **Tags:** UI review

## Description

Turn the generated UI-review direction into a stronger code-native visual system across Taskitty's non-board views: cohesive page framing, surface hierarchy, readable controls, and intentional empty and data states. Preserve existing workflows and board behavior.

## Comments (2)

> **unknown** — 2026-09-02T23:44:56.791Z
> Progress: auditing the existing view-specific markup and SCSS to replace the broad styling pass with tailored, coherent visual improvements.

> **unknown** — 2026-09-02T23:49:23.476Z
> Outcome: introduced a dedicated visual-polish layer for every non-board surface and guarded the board scrollbar thumbnail calculation against a tiny-track clamp panic found during desktop capture. Relevant files: frontend/style/scss/views/_visual-polish.scss, frontend/style/scss/main.scss, frontend/src/board.rs. Verification: CSS and dist rebuild passed; WASM frontend check passed with existing warnings; post-change desktop screenshots for all ten views were captured. The capture exposed the scrollbar panic, which is now compile-checked but has not yet been retested in a newly rebuilt desktop binary.

