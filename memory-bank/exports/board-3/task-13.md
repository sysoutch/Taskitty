# Task: Move AGENTS.md session rules into the Taskitty skill and introduce finishing comments (id=13)

> Exported from Taskitty at `2026-09-13T13:47:03.922Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-02T21:48:11.571Z
- **Tags:** Docs

## Description

_No description._

## Comments (1)

> **unknown** — 2026-09-02T21:49:40.787Z
> **Outcome:** The four session rules that lived in AGENTS.md now live once, in `.ai/skills/taskitty/SKILL.md`, as a new "Session workflow" section (read memory bank at start; check `.ai`/`.ai/skills/` for unfamiliar requests; create a tagged Taskitty task before working; start the API via `npm run taskitty:start-api` and never skip tags when wrapper commands are missing). AGENTS.md is now a single pointer line to the skill file. Also introduced the **finishing comment** term: it is added when work finishes (recording step 4), while **normal comments** stay explicitly reserved for progress updates while work is in flight — stated both in "Session workflow" and in the recording section.
> 
> - Skill TOC + intro updated to reference the merge from AGENTS.md; new section sits before Ground rules.
> - Board state had changed: board id=3 (now named "asfd") has no tags left, so a new **Docs** tag (id=29) was created per the skill rule and applied to this task; with no "To do" list anymore, the task went into Doing (list 6).
> 
> **Relevant files:**
> - `.ai/skills/taskitty/SKILL.md` — intro line, TOC bullet, new `## Session workflow` section, recording step 4 reworded to "finishing comment"
> - `AGENTS.md` — four rules removed; replaced with one-line pointer to the skill file
> 
> **Verification:** Both files re-read in full after editing — structure and content confirmed (TOC intact, all four rules present once, no leftover duplication). Docs-only change: no build/tests applicable. Live app behavior unaffected.

