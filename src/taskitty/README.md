# Taskitty integration boundary (planned)

Taskitty is the source of truth for autonomous work. This repository currently
ships a local bearer-authenticated API; it does not currently expose a Taskitty
MCP server. The next implementation phase must use the API contract in
`src-tauri/src/api.rs` and the repository README rather than Trello assumptions.

Confirmed read surfaces are `POST /v1/boards`, `POST /v1/boards/{id}`, and
`POST /v1/tasks/{id}`. Confirmed writes include `PATCH /v1/tasks/{id}` and
`POST /v1/tasks/{id}/comments` and `/reflections`. The API binds to loopback,
requires `Authorization: Bearer <token>`, and accepts an optional registered
workspace in request bodies where the endpoint supports it.

Task workflow is represented by task flags and board-configured routing, not a
fixed Trello-style status schema. In particular, confirm the target board's
lists and its routing rules before selecting, claiming, moving, reviewing, or
blocking a task.

## Next implementation boundary

The future integration should live below this directory and explicitly provide:

- an API client derived from the checked-in request/response types;
- task eligibility and claim/release logic that refetches after every mutation;
- durable checkpoints and a single-owner lease so concurrent agents cannot work
  on one task; and
- an event journal for progress, failures, commits, PR URLs, review outcomes,
  and stop conditions.

No Taskitty API calls, task selection, workflow moves, or autonomous loop are
implemented by this SDK bootstrap.
