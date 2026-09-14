# Task: Hierarchical Markdown export: board, lists, and full task files (id=137)

> Exported from Taskitty at `2026-09-14T17:08:35.565Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-13T10:51:25.584Z
- **Start:** 2026-09-13T00:00:00Z
- **Due:** 2026-09-20T00:00:00Z
- **Tags:** Feature, Automation API, Improvement
- **Members:** @Rainer

## Description

Export a board as a hierarchy: board Markdown lists only the board's lists; each list Markdown contains only task titles; and each task receives a dedicated Markdown file with full task metadata, description, checklists, and comments. Apply this consistently to the exporter, API, CLI, GUI, tests, and memory-bank convention.

## Comments (1)

> **Rainer** — 2026-09-13T10:57:56.794Z
> Cause: The multi-file Markdown export duplicated detailed task data in list files and did not produce task files, making memory-bank navigation noisy and task history incomplete.
> Solution: Changed the default board lists package to emit board-<id>.md as a list index, list-<id>.md task-name indexes, and full task-<id>.md exports. Updated the board export label and Markdown-export documentation.
> Findings: Verified with 7 focused model Markdown tests and cargo check -p taskitty. The hierarchy test asserts board, list, and task filenames plus full task content. A live CLI export needs the API sidecar rebuilt before it can use these source changes.
> Todos: Rebuild/restart the API or desktop app before regenerating memory-bank exports, because the currently installed release sidecar predates this source change.

