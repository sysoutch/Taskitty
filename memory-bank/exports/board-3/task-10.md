# Task: Add intro-post preset Markdown that the Blog studio reads and loads as an example blog post (id=10)

> Exported from Taskitty at `2026-09-14T13:41:22.134Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-02T20:34:48.709Z
- **Tags:** Feature

## Description

_No description._

## Comments (1)

> **unknown** — 2026-09-02T20:40:31.015Z
> **Outcome**: Added the new preset markdown `frontend/res/templates/blog-intro-post.md` — an example blog post that doubles as the blog's intro post. The Blog studio now reads it in at build time via `include_str!` and shows its content as the intro blog post: with both fields empty, a **Start with intro post** action appears in the editor header (same empty-state preset convention as the board presets), filling the title from the first `# heading` and loading the rest into the Markdown source pane with the preview on.
> 
> **Relevant files**:
> - `frontend/res/templates/blog-intro-post.md` — new preset markdown (example/intro blog post).
> - `frontend/src/blog.rs` — `INTRO_POST_MARKDOWN` constant, `split_intro_post()` helper, "Start with intro post" button in the editor head, and two unit tests.
> 
> **Verification**: `npm run check` compiles the workspace plus the wasm32 target cleanly (only pre-existing snake_case style warnings). `npm run test`: all 50 workspace tests pass, including the new `blog::tests::intro_post_splits_title_and_body` and `blog::tests::post_without_heading_keeps_full_text`. No visual verification in a running app this session — compile/test-level only.

