# Task: memory bank exports board and list markdown files need to include the added datetime of each task and when done, the done date time in front of each task (id=131)

> Exported from Taskitty at `2026-09-13T13:47:03.922Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-11T00:40:48.903Z
- **Start:** 2026-09-11T00:00:00.000Z
- **Due:** 2026-09-14T00:00:00.000Z
- **Tags:** Improvement
- **Members:** @Rainer

## Description

Memory-bank Markdown exports (board + list scope) must show each task's added datetime, and for done tasks the done datetime, in front of the card bullet. Currently only start/due dates are shown.

## Comments (2)

> **Rainer** — 2026-09-11T17:05:37.279Z
> Starting: will add added-datetime to every card bullet and done-datetime for completed cards in model/src/markdown.rs push_card_bullet (board + list scope).

> **Rainer** — 2026-09-11T17:07:46.540Z
> Cause: Memory-bank Markdown exports (board + list scope) only showed start/due dates on card bullets, so a reader of the snapshot could not tell when a task was created or when it was completed.
> Solution: In model/src/markdown.rs push_card_bullet, every card bullet now includes added <YYYY-MM-DD> from added_datetime, and done cards additionally include done <YYYY-MM-DD> from done_datetime (both via day_prefix). This flows through the shared renderer used by the Tauri command, local API endpoint and CLI, so GUI/API/CLI exports all show it. Updated two existing tests in markdown.rs to match the new bullet format.
> Findings: cargo test -p taskitty-model markdown: 6 passed. cargo check --workspace clean. Verified live via rebuilt release taskitty-api + export-markdown on board 3 (id=3): Doing list (id=6) shows added <date> on every card; Done list (id=12) done cards show both added and done dates.
> Todos: None

