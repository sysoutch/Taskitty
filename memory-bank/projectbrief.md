# Project Brief — Taskitty (Rust)

## What it is
A Rust re-implementation of **Taskitty**, a Trello-style kanban board app originally written in Unity/C# (original source: `C:\Files\git\Taskitty\Assets\URage\Taskitty\Scripts`). UI reference screenshot: `docs/taskitty-ui-reference.png`.

Core domain objects: **Boards → Lists → Cards (tasks)**, plus checklists/todos, comments, tags, members, milestones, attachments/notes.

## North-star goal
**Full database compatibility.** The app must open and save the exact same `taskitty.sqlite` files as the Unity original, so users can switch between the two apps at any time.
- The Unity DDL for all **19 tables** is preserved verbatim in `src-tauri/src/schema.rs` and runs on every DB open with `PRAGMA foreign_keys = ON` (cascade rules must behave like the original).
- Timestamps are stored as UTC ISO-8601 strings.

## Scope
Desktop app built with **Tauri 2 + Leptos/wasm**, adding Unity-parity features incrementally:
- ✅ Board CRUD, card editor (checklists, due dates), tags, comments, members — done earlier.
- ✅ Board drag-and-drop (cards within/between lists, list reordering) — rewritten with native HTML5 DnD handlers.
- ✅ Calendar tab (month grid of cards by start/due date).
- ✅ Milestones tab (categories + milestones with linked-card progress).
- ✅ Progress report tab (cards grouped by done-in version).

## Out of scope / constraints
- No mobile target; the `server/` crate is a dev-only axum browser for layout work (Tauri IPC intentionally unavailable there).
- Do not change the SQLite schema or timestamp format in ways that break Unity compatibility.
- Release profile is tuned for wasm size (`opt-level = "z"`, lto, panic=abort) — see root `Cargo.toml`.

## Workspace layout (root: `c:\Files\github\taskitty-suite\taskitty-rust` — moved into the taskitty-suite monorepo on 2026-09-30, was `c:\Files\github\taskitty-rust`)
| Crate | Path | Purpose |
| ----- | ---- | ------- |
| `taskitty-model` | `model/` | Shared domain structs, one per table (`board.rs`, `list.rs`, `task.rs`, `tag.rs`, `member.rs`, `checklist.rs`, `comment.rs`, `milestone.rs`, `note.rs`, `attachment.rs`, `calendar.rs`, `report.rs`). Serde in/out. |
| `taskitty` (Tauri app) | `src-tauri/` | Desktop shell + backend: `db.rs`, `schema.rs`, `query.rs`, `mutate.rs`, `lib.rs` (IPC commands). 8 unit tests here. |
| `taskitty-frontend` | `frontend/` | Leptos UI → wasm via Trunk into `frontend/dist/`. |
| `server` | `server/` | Optional axum dev server serving `frontend/dist/` in a plain browser. |

Note: as of 2026-09-30 the repo is a git repository (its own `.git`, branch `main`) nested inside the taskitty-suite folder; the suite root itself has no `.git`. Moving the checkout on disk invalidates cargo's `target/` cache (stale absolute paths in cached build-script outputs) — after any move, delete stale `build/*/output`+fingerprint entries or run `cargo clean`.
