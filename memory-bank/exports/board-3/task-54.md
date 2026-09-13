# Task: Optional author fields in taskitty.json with CLI attribution (id=54)

> Exported from Taskitty at `2026-09-13T12:55:19.109Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-06T20:52:28.444Z
- **Tags:** Feature, Automation API
- **Members:** @Rainer

## Description

Part of umbrella card "Profile, board member settings and taskitty.json author identity" (commit `e9c014f`). Optional `authorId`/`authorName` in `taskitty.json`; `project-config --author-id/--author-name` plus the config-author rule apply the configured member to CLI-created tasks/comments when run from that project root without an explicit workspace override. The repo's own `taskitty.json` now carries Rainer's identity (member 1).

## Comments (1)

> **Rainer** — 2026-09-06T20:53:04.692Z
> **Outcome:** taskitty.json authorId/authorName + project-config --author-id/--author-name; config-author rule attributes CLI-created tasks/comments to the configured member from that project root. Repo taskitty.json carries Rainer (member 1). **Files:** commit e9c014f. **Verification:** live - this split's cards and comments post as Rainer.

