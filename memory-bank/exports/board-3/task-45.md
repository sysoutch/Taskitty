# Task: SKILL.md: add names-with-ids reporting rule; fix start/stop action names (id=45)

> Exported from Taskitty at `2026-09-13T12:55:19.109Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-06T12:14:18.760Z
- **Tags:** Docs
- **Members:** @Rainer

## Description

_No description._

## Comments (1)

> **unknown** — 2026-09-06T12:14:47.263Z
> **Outcome:** Updated `.ai/skills/taskitty/SKILL.md` in two ways. (1) Added a **Report names with ids** rule to *Task management via the Taskitty CLI*: every summary/report of Taskitty state must pair each id with its human-readable name as returned by the CLI (`boards`, `board <id>`, `task <id>`), e.g. "card 'Ship CLI client' (id=44) in list 'Done' (id=12) on board 'My Project' (id=3)" — never bare ids like "list 12". Reinforced from the workflow-routing refetch guidance and step 6 of *Recording completed work*. (2) Live-testing this recording workflow ("first test") exposed that SKILL.md instructed `start-api`/`stop-api`, which the Node launcher does not accept (it printed usage); only the PowerShell/sh clients take those names, while `start`/`stop` are universal across all clients. All five occurrences in SKILL.md now say `start`/`stop`.
> 
> **Relevant files:** `.ai/skills/taskitty/SKILL.md` — new rule after *Workspace selection*; cross-references in *Workflow routing (auto-move) behavior* and recording step 6; lifecycle fixes in Session workflow, Local API intro, Lifecycle block, Task management prerequisites, and recording step 1.
> 
> **Verification:** Ran `node scripts/taskitty/taskitty-launcher.cjs start-api` from the repo root → usage text (unknown action), confirming the Node launcher only accepts `start`; source-checked: launcher switch has `case 'start'/'stop'`, taskitty.ps1 normalizes `start→start-api`/`stop→stop-api`, taskitty.bat delegates to ps1, and npm's `taskitty:start-api` maps to `node ... start`. Grep of SKILL.md shows zero remaining `start-api`/`stop-api` occurrences and the repo-reference scan stays clean (only false positives inside the word "report"). This card was created through the launcher from the project root with `taskitty.json` pinning board 'Taskitty-Rust' (id=3), list 'Normal Priority' (id=8).

