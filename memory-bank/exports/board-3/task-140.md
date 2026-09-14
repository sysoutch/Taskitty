# Task: Turn the Cline SDK example into a bounded Taskitty worker runner (id=140)

> Exported from Taskitty at `2026-09-14T14:53:01.879Z`.

- **State:** open
- **List:** Cancelled (id=84)
- **Added:** 2026-09-13T11:22:41.749Z
- **Start:** 2026-09-13T00:00:00Z
- **Due:** 2026-09-20T00:00:00Z
- **Tags:** Feature, Automation API, Improvement
- **Members:** @Rainer

## Description

Evolve npm run agent from a smoke test into a Cline SDK-powered, bounded single-worker Taskitty runner using only existing bundled CLI commands. It must use a local process lock, require explicit completion reporting verified through the CLI before another task can run, support dry-run, and document the limitation that Taskitty lacks a distributed lease.

## Comments (1)

> **Rainer** — 2026-09-13T11:27:29.123Z
> Implemented the Cline SDK bounded Taskitty worker runner in src/agent.mts. It now exposes the SDK default read/search/edit/shell tools, reads the repository-owned autopilot skill, runs only one task by default, requires report_task_outcome, verifies a completed task is Done through the bundled CLI before another pass, and uses a local PID lock with stale-lock recovery. Added CLINE_AGENT_MAX_TASKS and CLINE_AGENT_TIMEOUT_MS configuration. npm run typecheck and npm run agent -- --dry-run pass. A first live pass was deliberately stopped after it produced no Taskitty mutation or source change and held its lock without visible progress; the runner now has a 15-minute configurable abort timeout. Distributed duplicate prevention remains blocked by Taskitty lacking an atomic lease/claim API.

