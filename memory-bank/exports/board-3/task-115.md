# Task: Apply display font to remaining view headers (id=115)

> Exported from Taskitty at `2026-09-13T11:55:56.358Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-09T16:24:41.194Z
- **Start:** 2026-09-09T16:25:07.000Z
- **Due:** 2026-09-09T19:25:07.000Z
- **Tags:** UI review, Improvement
- **Members:** @Rainer

## Description

# Apply display font to remaining view headers

User feedback (2026-09-09): "some of the views dont use the new font yet in headers" â€” with screenshots of Workspaces, Blog post, Project Outlook, Mind map and FlowChart titles.

Card 104 bundled Quicksand (body) + Luckiest Guy (display face) and applied `$font-display` to `.board-title-row h2`, `.cal-head h2`, `.ms-head h2`, `.rep-head h2`, `.notes-head h2`, `.settings-head h2`, `.list-head .row-name`. The remaining view headers still fall back to the Quicksand body face:

- Project Outlook â€” `.outlook-head h2` (frontend/src/outlook.rs)
- Blog post â€” `.blog-head h2` inside `main.blog-view` (frontend/src/blog.rs; scope to `.blog-head`, NOT `.blog-view h2`, which would also hit Markdown preview headings)
- Mind map â€” `.mind-map-head h2` / `.diagram-toolbar h2` (frontend/src/mindmap.rs)
- Workspaces â€” `.ws-head h3` (note: h3, not h2; frontend/src/workspace.rs)
- FlowChart title â€” editable `<input>` in `.flow-title-block` (frontend/src/flowchart.rs), the only header that is an input element

Fix: extend the grouped `$font-display` selector list in `frontend/style/scss/base/_foundation.scss`, rebuild css + dist-css, verify computed font-family live at 127.0.0.1:3000 for each view (board/cal/ms/rep/notes/settings already verified in card 104).

## Comments (1)

> **Rainer** — 2026-09-09T16:35:24.710Z
> **Outcome:** All remaining view headers now use the Luckiest Guy display face (card 104's typography), matching board/cal/ms/rep/notes/settings heads and kanban column titles. Extended the grouped `$font-display` selector list in `frontend/style/scss/base/_foundation.scss` with `.outlook-head h2`, `.ws-head h3` (Workspaces uses an h3, not h2), `.blog-head h2` (scoped to the header element â€” NOT `.blog-view h2`, which would also restyle Markdown preview headings), `.mind-map-head h2`, and `.flow-title-block input` (the FlowChart editable document title â€” the only view header that is an `<input>`).
> 
> **Relevant files:** `frontend/style/scss/base/_foundation.scss`; regenerated `frontend/style/main.css` + `main.min.css` (+ dist) via `npm run css` / `npm run dist-css`. CSS-only change, no Rust/wasm rebuild needed.
> 
> **Verification:** Live at 127.0.0.1:3000 with data-theme=paper on both `<html>` and `.app`: computed font-family on `.outlook-head h2` ("Project Outlook"), `.blog-head h2` ("Blog post"), `.mind-map-head h2` ("Mind map"), `.ws-head h3` ("Workspaces") and `.flow-title-block input` ("Product delivery architecture") all resolve to the `"Luckiest Guy", Quicksand, ui-sans-serif, system-ui, sans-serif` stack; regression: board title + kanban row names unchanged. Served main.min.css confirmed to carry the full 12-selector group. Screenshots: verify-final-board-paper.png (board view), verify-final-outlook-paper.png (outlook header). Desktop shell picks this up on the next release rebuild.

