# Planned: autonomous orchestration & Taskitty integration boundary

> **Status (2026-09-26): parked.** The related work was cancelled in Taskitty —
> "Turn the Cline SDK example into a bounded Taskitty worker runner" (id=138) and
> "Integrate OpenAI Symphony with safe Taskitty task orchestration" (id=139). This file
> preserves the design constraints from the former `src/orchestration/README.md` and
> `src/taskitty/README.md` placeholders in case the phase is revisited. Nothing under
> `src/` implements any of this; both placeholder directories were removed when these
> notes migrated here (the Cline SDK example `src/agent.mts` from the same original work
> was already deleted earlier).

## Autonomous orchestration (planned)

The next phase will compose Taskitty's verified local API with Cline agents:

`Taskitty -> planner -> coder -> tester -> reviewer -> Taskitty update`

It must persist a checkpoint before dispatch, enforce configurable concurrency,
and require a Taskitty-backed claim before any specialized agent begins work.
The coordinator must stop on configured conditions and must not fetch another
task until the current task has an explicit recorded outcome.

## Taskitty integration boundary (planned)

Taskitty is the source of truth for autonomous work. This repository ships a local
bearer-authenticated API; typed Taskitty operations are also exposed to agents through
the bundled `taskitty` MCP server/CLI (see `.agents/skills/taskitty/SKILL.md`). Any new
integration must use the API contract in `src-tauri/src/api.rs` and the repository README
rather than Trello assumptions.

Confirmed read surfaces are `POST /v1/boards`, `POST /v1/boards/{id}`, and
`POST /v1/tasks/{id}`. Confirmed writes include `PATCH /v1/tasks/{id}` and
`POST /v1/tasks/{id}/comments` and `/reflections`. The API binds to loopback,
requires `Authorization: Bearer <token>`, and accepts an optional registered
workspace in request bodies where the endpoint supports it.

Task workflow is represented by task flags and board-configured routing, not a
fixed Trello-style status schema. In particular, confirm the target board's
lists and its routing rules before selecting, claiming, moving, reviewing, or
blocking a task.

### Next implementation boundary

The future integration should live in a dedicated source directory (the former
`src/taskitty` placeholder was removed) and explicitly provide:

- an API client derived from the checked-in request/response types;
- task eligibility and claim/release logic that refetches after every mutation;
- durable checkpoints and a single-owner lease so concurrent agents cannot work
  on one task; and
- an event journal for progress, failures, commits, PR URLs, review outcomes,
  and stop conditions.

No Taskitty API calls, task selection, workflow moves, or autonomous loop are
implemented by this repository yet.
