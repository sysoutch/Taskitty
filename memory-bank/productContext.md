# Product Context — Taskitty (Rust)

## Why this project exists
The user runs the Unity/C# Taskitty app and wants a native Rust/Tauri replacement that drops in seamlessly: same data, same behavior. The Unity version is the reference implementation for both features and file format.

## Problems it solves
- No Unity runtime dependency; faster startup and lighter footprint on desktop (Windows, WebView2).
- Continuity with existing boards: a user's `taskitty.sqlite` (per-user data dir, `%APPDATA%\taskitty\taskitty.sqlite` on Windows) must open unmodified.

## How it should work
- One database per app instance; schema bootstrapped from the verbatim Unity DDL on every open (idempotent).
- Reads: `query.rs` loads a full board graph in one pass (lists → tasks → checklists/todos/comments/tags/milestones) and resolves member names.
- Writes: `mutate.rs` performs create/rename/remove/add/move/save/delete; positions are **renumbered densely after moves**, mirroring Unity's `UR_TkWorkspace.UpdateTaskPositions`. Preserve this invariant for any new move-type feature (lists, cards).
- UI is a single-page Leptos CSR app with a left rail switching between four main views: **Boards** (kanban), **Calendar**, **Milestones**, **Progress report**.

## User experience goals
- Feature parity with Unity panels: kanban board (`UR_TkWorkspace` family), calendar view panel, milestones panel, progress reporter view panel.
- Board interactions should feel like Trello/Unity original: drag cards between columns and reorder lists by dragging; inline renames; quick "add card/list" inputs per column/header.
- Status line at the bottom of the window reports transient IPC errors (never crash on a failed command).
