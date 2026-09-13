# Task: visual markdown and html support for task titles and descriptions in task card and "edit task" also for links like  <a href="https://urage.net/" target="_blank">https://urage.net/</a> (id=59)

> Exported from Taskitty at `2026-09-13T13:47:03.922Z`.

- **State:** done, doing
- **List:** Done (id=12)
- **Added:** 2026-09-06T21:41:56.280Z
- **Start:** 2026-09-06T07:34:00.000Z
- **Tags:** Feature
- **Members:** @Rainer

## Description

_No description._

## Comments (2)

> **Rainer** — 2026-09-06T23:22:40.221Z
> Starting implementation: safe rich renderer (CommonMark + allowlisted raw HTML) in frontend/src/markdown.rs, card title rendering in board.rs, live previews in the Edit Task modal, and a new open_external_url Tauri command so links like <a href=... target=_blank> actually open in the system browser.

> **Rainer** — 2026-09-07T07:46:05.555Z
> **Outcome**: Task titles and descriptions now render safe rich Markdown/HTML on board cards and in the Edit Task modal (bold, italic, headings, lists, code, links), raw HTML is allowlist-sanitized (`<script>`/`<iframe>`/event handlers dropped; images kept only with http(s) sources — an image without a safe src is dropped entirely), and any link (Markdown or raw `<a target="_blank">`) opens in the system browser via a new `open_external_url` Tauri command instead of navigating the WebView. Anchor clicks are intercepted before card/modal activation, so clicking a title link neither navigates the app nor opens the editor.
> 
> **Relevant files**:
> - `frontend/src/markdown.rs` — new pulldown-cmark renderer + stateful raw-HTML sanitizer (allowlisted tags/attrs, safe http(s) URLs only, drop-content containers) with unit tests
> - `src-tauri/src/lib.rs` — `open_external_url` command (shell open, http/https validation)
> - `frontend/src/ipc.rs` — IPC wrapper for the new command
> - `frontend/src/app.rs` — shared anchor-click helper (`handle_rich_link_click`) + link-open plumbing
> - `frontend/src/board.rs` — card title rendered through the sanitizer; anchor clicks intercepted before card activation
> - `frontend/src/editor.rs` — live title/description `.field-preview`s with the `open_editor_rich_link` helper
> - `frontend/style/scss/board/_kanban.scss`, `frontend/style/scss/components/_editor.scss` (+ regenerated `main.css`/`main.min.css`) — styling for rich card titles and previews
> 
> **Verification**:
> - `cargo test --workspace`: all green (frontend 48 tests incl. sanitizer cases, src-tauri lib 27, model 3)
> - Desktop e2e over CDP: existing smoke script passed; a Markdown-specific run verified 14/14 assertions — card title renders `<strong>` + safe anchor with `target="_blank" rel="noopener noreferrer"`; `<script>`, hostile `<img src=x onerror=...>`, and `<iframe>` stripped/demoted; editor previews render inline title markdown, headings/lists/safe links in the description; clicking a card-title anchor did not change the WebView URL (`tauri.localhost`) nor open the editor, while a new browser process appeared (system browser opened the link)
> - Screenshots + report: `test-results/desktop-e2e/task59-markdown/` (`report-mdverify.json`, `01-card-markdown-rendered.png`, `02-editor-previews.png`, `03-cleaned-up.png`)
> - User confirmed the built app works and performed their own build

