# Task: Memory-bank workflow: read exported board markdown before starting work; update SKILL.md (id=93)

> Exported from Taskitty at `2026-09-14T13:41:22.134Z`.

- **State:** done, doing
- **List:** Done (id=12)
- **Added:** 2026-09-07T18:34:51.394Z
- **Start:** 2026-09-07T18:35:00.000Z
- **Due:** 2026-09-08T18:34:00.000Z
- **Tags:** Docs

## Description

New convention to reduce double documentation between Taskitty cards/comments and the hand-written memory bank: before starting work on an existing board, export the relevant board/list as Markdown into memory-bank/exports/ through the new CLI action (export-markdown) and read those files for context. Hand-written memory-bank notes then only carry what is not derivable from Taskitty itself (session decisions, gotchas, verification evidence).

Update .ai/skills/taskitty/SKILL.md with a dedicated section plus the CLI reference entry; small AGENTS.md tweak so session start reads exports too.

## Comments (1)

> **Rainer** — 2026-09-07T20:26:54.543Z
> **Outcome:** Exported Markdown is now a first-class memory-bank context source, and the Taskitty skill documents it.
> 
> - Created `memory-bank/exports/` with a README stating the convention: exports are refreshable artifacts (safe to regenerate/delete), not hand-written notes; hand-written memory-bank files should cover only what cannot be derived from the board itself.
> - `.ai/skills/taskitty/SKILL.md`: new **Markdown export and memory-bank** section covering the `export-markdown` command for both CLI clients, scope/filter semantics (identical to the GUI filter panel), and the memory-bank convention; added a section-index entry and a Session workflow rule to read relevant exports before starting work.
> 
> **Relevant files:** memory-bank/exports/{README.md,board-3.md,list-6.md}, .ai/skills/taskitty/SKILL.md.
> 
> **Verification:** Live exports written into `memory-bank/exports/` via the running API (board 3 full export + list 6); SKILL.md command examples cross-checked against the implemented CLI flags and the API request body shape.

