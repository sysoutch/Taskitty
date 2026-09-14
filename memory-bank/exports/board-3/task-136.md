# Task: improve "task completion" window (id=136)

> Exported from Taskitty at `2026-09-14T18:06:33.790Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-13T10:27:49.273Z
- **Start:** 2026-09-14T13:58:35Z
- **Due:** 2026-09-14T23:59:59Z
- **Tags:** Improvement, Short task, UI review
- **Members:** @Rainer

## Description

Redesign the task-completion ("Reflections") window to match the attached mockup (task cover).

Target layout:
- Header row: green check badge + "COMPLETED" pill on the left, bordered X close button on the right.
- Large bold "Finished: <task name>" title with the muted reflection subtitle below.
- Six prompt sections as icon cards (Cause ?, Solution lightbulb, Troubles !, Findings chart, Todos list, Other …), each with a tinted circular icon, bold title + prompt line, and a chevron when collapsed; Cause carries a red required asterisk.
- Expanded section: accent-tinted card border/background, "I've already covered this in the task" checkbox on the right of the header row, textarea (500 char limit) with live 0/500 counter bottom-right.
- Divider, then icon checkboxes for "Create a Blog Post (draft in Notes)" and "Create a Follow-up Task".
- Footer: Skip + gradient "Save + Close" button with save icon.

Behavior stays as-is: accordion (one open at a time, Cause starts open), covered sections skipped in the composed note, Todos lines become tasks in the pre-routing source list (card 129), blog draft to Notes, follow-up card creation.

## Comments (1)

> **Rainer** — 2026-09-14T14:48:55.759Z
> Cause: The completion note overlay was still a plain textarea dialog while the rest of Taskitty moved to the Reflections design language; card 136 asked for the window to be redesigned to match the attached mockup (task cover).
> Solution: Rebuilt the completion overlay as a "Reflections" panel matching the mockup: header row (green check badge + COMPLETED pill left, bordered X close right), large "Finished:" title with muted subtitle, then six accordion sections — Cause*, Solution, Troubles, Findings, Todos, Other — each a tinted icon card with its own "I've already covered this in the task" checkbox and a 0/500 character counter. Below: divider + two toggle rows (Create a Blog Post / draft in Notes, Create a Follow-up Task) and a Skip / Save+Close footer. Cause opens by default; only one section expands at a time.
> 
> Files changed:
> - frontend/src/app.rs — replaced the old DoneNoteOverlay body with `reflection_panel` + helpers (`refl_section`, `refl_icon_circle`, `refl_toggle_row`, `refl_covered_label`); added per-section covered-checkbox state and live counters; wired Save+Close/Skip to the existing save path.
> - frontend/style/scss/views/_reports.scss — new `.done-note-overlay.reflections` styles (header, badge, accordion cards, tinted icon circles, toggles, footer) using existing tokens.
> - frontend/style/main.css + main.min.css — regenerated via `npm run css`.
> Troubles: - In browser mode `toggle_done` has no IPC path (Tauri-only), so the overlay could not be triggered naturally for visual checks. Added a temporary `?debug-done-note=<task_id>` URL hook in app.rs to open it directly, verified, then removed the hook before shipping and rebuilt.
> - Discovered that on Taskitty-family light themes `.btn.primary` is intentionally flattened to white by the `taskitty-light-surfaces` mixin (specificity 0,3,0 beats .btn.primary's 0,2,0), so Save+Close only shows its purple gradient on paper/default themes. Kept this app-wide convention rather than special-casing one button.
> Findings: Verified live at 127.0.0.1:3000 (browser mode) with a temporary debug hook: header/title/subtitle/accordion/toggles/footer all match the mockup; accordion switches sections correctly, the character counter updates live (confirmed "30/500" after typing), and covered checkboxes toggle. Screenshots captured in taskitty-purple light, paper light (pixel-matches the mockup including the gradient Save+Close button with save icon), and dark mode — tinted icon circles stay legible on all three. 0 console errors across the session. `cargo check -p taskitty-frontend --target wasm32-unknown-unknown` clean; final trunk build + dist-css succeeded after removing the debug hook.
> Other: The Save+Close → save_reflections wiring (section note composition via compose_reflection_note, covered flags, Todos→source-list tasks, blog/follow-up flags) is compile-verified and code-reviewed; the API path it feeds was already verified end-to-end in card 129. A live desktop-mode save round-trip was not exercised here because browser mode cannot mutate data (toggle_done/save are Tauri-only). The temporary ?debug-done-note verification hook was removed before the final build, and the pre-existing uncommitted Cargo.toml change (lucide-leptos "photography" feature from earlier work on this board) is included in the commit.

