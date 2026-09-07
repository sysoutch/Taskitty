# Introducing Taskitty-Rust: a familiar board, rebuilt for the desktop

Taskitty-Rust is a Rust re-implementation of the original Unity Taskitty: a desktop kanban workspace for turning plans into visible, actionable work.

The goal is not to reinvent the board. It is to keep the parts people already rely on—the boards, lists, cards, tags, members, dates, checklists, comments, milestones, and notes—while giving the app a focused Rust, Tauri, and WebAssembly foundation.

## Compatibility is the starting point

The most important promise in Taskitty-Rust is practical: it works with the same Taskitty SQLite data model as the Unity app. The project preserves the Unity schema and its UTC date format, so an existing Taskitty database remains the source of truth rather than becoming a one-way import.

That changes the migration story. You can try the Rust desktop app against a real workspace, move between implementations when needed, and keep your data in a portable local database.

## The work stays on the board

At its center, Taskitty-Rust is a fast desktop board:

- Create boards, lists, and cards, then reorder cards or whole lists where the work belongs.
- Use tags, members, checklists, comments, due dates, attachments, and covers to give each card enough context to be useful.
- Track work from several angles with a calendar, milestones, progress reports, roadmaps, and project outlooks.
- Keep large boards workable with viewport-aware list loading while preserving stable list shells and drop targets.

The interface is deliberately a work surface, not a dashboard that asks you to admire it. Dark, neutral structural surfaces keep the content in focus; color is saved for task state, tags, and the actions that need attention.

## Built for a desktop workflow

The app combines a native Tauri shell with a Leptos/WebAssembly interface and a bundled SQLite database layer. That combination keeps everyday interaction local and responsive while still making the project approachable for people who want automation.

Taskitty-Rust also includes an authenticated, loopback-only automation API. It is intentionally local: scripts can work with the active registered workspace without turning a personal board into a public service. Release builds ship with companion CLI clients, so an installed copy can be automated without requiring a source checkout, Node, or Cargo.

## More than a board view

Boards remain the home of the work, but planning needs different lenses. The calendar organizes cards by start and due dates. Milestones connect work to delivery phases. Progress reports and changelogs turn completed cards into a shareable narrative. Project Outlook uses assigned duration tags to make capacity and forecast assumptions explicit instead of hiding them behind a vague completion bar.

The recent calendar work also keeps busy months readable: each day has a consistent height, overflow is summarized as “more tasks,” and a focused cell expands only when you ask it to. Cards still open for editing and can be moved to another day directly.

## Try it, keep control of your data

Taskitty-Rust is for people who want their planning tool to stay close to their work: local-first, desktop-native, and compatible with an existing Taskitty workspace. The project is still growing toward full Unity feature parity, but the board, planning views, automation surface, and compatibility foundation are already in place.

If you have a Taskitty database, bring it along. If you are starting fresh, create a board and let the work tell you what structure it needs.
