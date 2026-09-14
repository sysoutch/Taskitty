# Task: Add scrollbar to completion (Reflections) window (id=143)

> Exported from Taskitty at `2026-09-14T17:08:35.565Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-14T15:50:51.015Z
- **Start:** 2026-09-14T15:00:00Z
- **Tags:** Short task, Bug, UI review
- **Members:** @Rainer

## Description

The Reflections completion window can outgrow short desktop windows with no usable scrollbar; the Skip / Save+Close footer must stay reachable. Make the section list scroll internally while header and action footer stay pinned.

## Comments (1)

> **Rainer** — 2026-09-14T17:06:46.754Z
> Cause: User reported the completion window needs a scrollbar: on short desktop windows the Reflections panel pressed against the screen edge and the action footer could become unreachable.
> Solution: Restructured .done-note-overlay.reflections into a fixed-height flex column (max-height min(92vh, 860px), overflow hidden). Wrapped accordion + options in a new .refl-scroll element (flex 1 1 auto; min-height 0; overflow-y auto; overscroll-behavior contain) so only the middle scrolls. Header badge row, title and Skip/Save+Close footer (.refl-footer, flex none) stay pinned at all window sizes.
> Findings: Panel-level max-height + overflow alone does not guarantee action-button reachability; pinning the footer outside the scroll container keeps primary actions available whenever content overflows. Verified live in browser mode via a temporary debug hook: 980x640 (panel capped 589px, scroller 328/660, footer visible) and 1000x950 (capped 860px).
> Todos: Rebuild the desktop app to pick up the fix. If very short screens still feel cramped, consider shrinking the default Cause textarea height.

