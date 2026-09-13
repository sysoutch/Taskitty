# Task: do not document work in memory-bank that has been documented in a task already (id=128)

> Exported from Taskitty at `2026-09-13T12:55:19.109Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-11T00:31:03.965Z
- **Start:** 2026-09-13T00:00:00Z
- **Due:** 2026-09-14T00:00:00Z
- **Tags:** Short task, Docs, Improvement
- **Members:** @Rainer

## Description

Do not re-document in hand-written memory-bank files work that is already documented as a Taskitty task. The task record — description, progress comments, and finishing reflection — is the durable account of completed work; duplicating it into notes such as session-context or progress files creates two sources that drift apart. Hand-written memory-bank notes stay reserved for context that cannot be derived from Taskitty (rationale, external constraints, decisions made outside Taskitty).

Deliverable: codify this rule by updating `.agents/skills/taskitty/SKILL.md` and its `references/memory-bank.md`.

## Comments (2)

> **Rainer** — 2026-09-13T11:40:02.131Z
> Implemented: codified the no-duplication rule in the Taskitty skill docs, as requested by this card ("also update the taskitty/skills/skill.md").
> 
> Changes (markdown only):
> - .agents/skills/taskitty/SKILL.md — new Core-rules bullet: do not re-document work already recorded as a Taskitty task in hand-written memory-bank files; Memory-bank section expanded to name what hand-written notes are for and why duplicating completed work creates two drifting sources.
> - .agents/skills/taskitty/references/memory-bank.md — new paragraph under "Hand-written memory-bank files": the task record (description, progress comments, finishing reflection) is the durable account of completed work; a short pointer (card name + id) for orientation is fine, restating its content is not.
> 
> Verification: re-read both edited sections in full and confirmed they are consistent with existing conventions (exports remain refreshable artifacts; the "Do not duplicate Taskitty data" list is unchanged and complementary). Grepped every markdown file under .agents/ for memory-bank guidance — no conflicting instruction remains that would direct agents to copy completed work into notes. No build or test run was required because the change is documentation-only.

> **Rainer** — 2026-09-13T11:55:44.985Z
> Cause: Hand-written memory-bank files had been duplicating work already recorded as Taskitty tasks: task descriptions, status, dates and comments restated into session-context/progress notes created two sources that drift apart. This card asked to codify the no-duplication rule in the skill docs so future sessions treat the task record (description, progress comments, finishing reflection) as the durable account of completed work.
> Solution: Codified the rule in both deliverable files: (1) .agents/skills/taskitty/SKILL.md - new Core-rules bullet (do not re-document work already recorded as a Taskitty task in hand-written memory-bank files; the task and its comments/reflections are the record of that work) plus an expanded Memory-bank section naming what hand-written notes are for (rationale, external constraints, decisions made outside Taskitty, durable context) and why duplicating completed work creates two drifting sources. (2) .agents/skills/taskitty/references/memory-bank.md - new paragraph under Hand-written memory-bank files: the task record is the durable account; a short pointer (card name + id) for orientation is fine, restating its content is not. Committed in the skills repo as 6d89627 together with pending per-list markdown export client/docs updates (launcher.cjs/ps1 multi-file handling plus cli.md/memory-bank.md docs).
> Findings: Independently verified in this session: re-read both edited sections in full - the rule is present and consistent with existing conventions (exports remain refreshable artifacts, do-not-duplicate list unchanged). Grepped every markdown file under .agents/ for memory-bank guidance - no conflicting instruction remains that would direct agents to copy completed work into notes. Live-verified the committed CLI client changes: export-markdown 3 --scope task --task-id 128 (single-file, stdout) and export-markdown 3 --out <dir> (multi-file: board index + 9 list indexes + 101 task files = 111 files written). No build or test run was required for the rule itself; it is a documentation-only change.

