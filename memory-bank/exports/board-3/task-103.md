# Task: in edit task tag section, auto suggest tags when name or description contains 1 or more tag name (id=103)

> Exported from Taskitty at `2026-09-13T13:47:03.922Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-08T22:28:15.248Z

## Description

_No description._

## Comments (1)

> **Rainer** — 2026-09-09T00:32:18.100Z
> **Outcome:** The edit-task "Tags & estimates" section now auto-suggests tags: any board tag whose name appears (case-insensitive) in the card's name or description is listed under a new "Suggested from text:" row as clickable chips — one click assigns it. Already-assigned tags are never suggested, and the row stays hidden when nothing matches. Suggested chips use a dashed accent border to distinguish them from the regular "Add existing" chips.
> 
> **Relevant files:**
> - `frontend/src/editor.rs` — `tag_section()` computes suggestions from name + description against unassigned board tags and renders the suggestion row (same `assign_tag_flow` as existing chips)
> - `frontend/style/scss/components/_editor.scss` — `.tag-editor-suggested` layout + dashed accent chip style
> 
> **Verification:**
> - Live browser check at http://127.0.0.1:3000 on board General (id=3): card 57 ("extend 'finishing comment' feature", tagged Improvement) shows suggestions Feature + Bug from its text, with the already-assigned Improvement correctly excluded; card 102 (no tag names in its text) shows no suggestion row while all eight tags remain under "Add existing".
> - Computed style check: suggested chips render `border-style: dashed` with the active theme's accent color.

