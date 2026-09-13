# Task: Include the board id in generated taskitty.json project configs (id=14)

> Exported from Taskitty at `2026-09-13T13:47:03.922Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-02T22:01:36.512Z
- **Tags:** Docs

## Description

_No description._

## Comments (1)

> **unknown** — 2026-09-02T22:25:03.484Z
> Generated taskitty.json configs now carry the project's default documentation board. write_project_config accepts optional boardId/boardName and writes them alongside databasePath; Workspaces → Link this project gained a Default board selector (defaults to the first available board, empty workspaces get no field) that is threaded through the confirm dialog into the config. This repo's taskitty.json now pins board 3 ("Taskitty-Rust"), and its howToUse plus SKILL.md/README tell scripts to use that id for taskitty:tags / create-tag / board lookups instead of guessing from taskitty:boards. Verified with cargo check (workspace + wasm32) and the full test suites (27 frontend tests, all lib/model tests passing).

