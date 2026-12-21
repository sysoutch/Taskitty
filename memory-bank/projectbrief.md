# Project Brief — Taskitty (Rust)

## What it is
A Rust re-implementation of **Taskitty**, a Trello-style kanban board app originally written in Unity/C# (original source: `C:\Files\git\Taskitty\Assets\URage\Taskitty\Scripts`). UI reference screenshot: `docs/taskitty-ui-reference.png`.

Core domain objects: **Boards → Lists → Cards (tasks)**, plus checklists/todos, comments, tags, members, milestones, attachments/notes.

## Product decisions (agreed with Rainer, 2026-12-21)
These settle what Taskitty is and what it is not. Change them only with Rainer.

- **Audience:** solo developers and makers who work with AI coding agents. Rainer is the first user. Teams are out of scope: no roles, invites, admin or real-time merge work.
- **Pitch:** the local-first task board built for working with AI agents. Kanban is the means, not the headline. The MCP server, CLI, skill and agent context are the product's own edge.
- **Money:** free and MIT. Self-hosting is the only public offer. `taskitty.urage.net` stays a closed instance with accounts added by hand.
- **Time:** a tool Rainer maintains for his own work with a capped share of his time, not a second main product. Prefer the small fix over the big rebuild.
- **Unity edition:** stays in use as a permanent second app on the same database format (an in-editor board for game developers). Neither app replaces the other. It will get PostgreSQL later; that is parked and not part of 1.0.
- **Sharing:** PostgreSQL workspaces are the path for anything shared or used by both apps. Server snapshot sync stays for one person's boards on their own devices, with no merging. Its remaining work is only the conflict-choice dialog, the remote-change notice and owner force-push.
- **Android (Taskitty-Go) and the browser client:** companion and light client, snapshot-only, no parity with the desktop app.
- **Agent tooling:** the MCP server and CLI move into this repo and ship in the installer with a "Connect Claude Code / Codex / Cline" button in Settings. The Node script ships as it is (the button checks for Node); a Rust port comes after 1.0. This repo is the single source of the Taskitty skill; other copies are installed output and are not edited by hand.
- **Extras:** voice (Whisper, Kokoro), the LLM module, the ComfyUI tab, the Matrix bot, the Cline worker and the blog publisher are personal or experimental and off by default. No new views until 1.0.

### Desktop 1.0 (milestone "Desktop 1.0")
1. Release blocked on the test job; public repo clean-up.
2. Schema document for Unity and Rust.
3. MCP and CLI in the installer with the Connect button.
4. Extras off by default; README rewritten around the pitch; settings persistence.
5. The three snapshot sync pieces.
6. Linux and macOS builds (unsigned, best-effort) and an in-app "new version available" notice. Windows code signing stays parked.

Undo/redo, keyboard shortcuts and the other README parity items are 1.1.

## Hard constraint: database compatibility with Unity
The app must open and save the exact same `taskitty.sqlite` files as the Unity original, so users can switch between the two apps at any time.
- The Unity DDL for all **19 tables** is preserved verbatim in `src-tauri/src/schema.rs` and runs on every DB open with `PRAGMA foreign_keys = ON` (cascade rules must behave like the original).
- **Schema rule:** the 19 Unity tables are never altered. The Rust app only adds new tables that Unity ignores (as it did with `board_member`). One schema document in this repo is the source both apps follow.
- Timestamps are stored as UTC ISO-8601 strings.

## Scope
Desktop app built with **Tauri 2 + Leptos/wasm**, adding Unity-parity features incrementally:
- ✅ Board CRUD, card editor (checklists, due dates), tags, comments, members — done earlier.
- ✅ Board drag-and-drop (cards within/between lists, list reordering) — rewritten with native HTML5 DnD handlers.
- ✅ Calendar tab (month grid of cards by start/due date).
- ✅ Milestones tab (categories + milestones with linked-card progress).
- ✅ Progress report tab (cards grouped by done-in version).

## Out of scope / constraints
- No mobile target in this repo (the Android companion Taskitty-Go is its own repository); the `server/` crate is a dev-only axum browser for layout work (Tauri IPC intentionally unavailable there).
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
