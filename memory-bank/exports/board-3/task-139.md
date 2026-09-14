# Task: Integrate OpenAI Symphony with safe Taskitty task orchestration (id=139)

> Exported from Taskitty at `2026-09-14T14:53:01.879Z`.

- **State:** open
- **List:** Cancelled (id=84)
- **Added:** 2026-09-13T11:09:33.336Z
- **Start:** 2026-09-13T00:00:00Z
- **Due:** 2026-09-20T00:00:00Z
- **Tags:** Feature, Automation API, Improvement
- **Members:** @Rainer

## Description

Integrate the current official OpenAI Symphony specification with Taskitty as the task source of truth, starting with one safely claimed isolated Codex worker and then configurable concurrency. Derive the adapter from Taskitty's real API/MCP interfaces; do not invent tracker schema or lifecycle endpoints.

## Comments (1)

> **Rainer** — 2026-09-13T11:09:33.895Z
> Blocked after inspecting OpenAI Symphony SPEC.md, its current Elixir reference documentation, the installed environment, and Taskitty's API source. Official Symphony is a spec plus an experimental Elixir implementation; its included adapters are Linear, GitHub Issues, Jira Cloud, Asana, and GitLab, not Taskitty. Elixir and Mix are not installed, and published self-contained reference releases do not target Windows. Taskitty has a loopback bearer API but no MCP server, atomic task lease/claim, claim owner/expiry, or stale-claim recovery field/endpoint; setting doing through PATCH is not a safe distributed claim. Building one end-to-end task would therefore require a deliberate Taskitty schema/API extension plus a Symphony tracker adapter, neither of which can be invented under the requested interface constraint.

