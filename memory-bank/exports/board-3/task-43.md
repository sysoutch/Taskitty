# Task: Generate and save taskitty.json through the local API (id=43)

> Exported from Taskitty at `2026-09-14T17:08:35.565Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-06T01:19:52.387Z
- **Tags:** Automation API

## Description

User request: it would be nice to have the ability to generate and save a taskitty.json through the API.

The server endpoint POST /v1/project-config already exists (src-tauri/src/api.rs) and the desktop Workspaces view can create taskitty.json, but the release CLI clients (scripts/taskitty/taskitty-launcher.cjs and the Node-free taskitty.ps1) expose no action for it. Add a project-config action to both clients plus an npm alias so any project can link itself to a registered Taskitty workspace without raw HTTP calls.

## Comments (2)

> **unknown** — 2026-09-06T01:20:57.544Z
> Implementing: adding project-config action to both CLI clients (Node launcher + PowerShell) plus npm alias, then docs and live verification.

> **unknown** — 2026-09-06T01:28:04.644Z
> **Outcome:** taskitty.json can now be generated/saved through the local API from any project via the release CLI clients. Added a `project-config [directory] [--replace] [--board-id N --board-name "name"]` action to both scripts/taskitty/taskitty-launcher.cjs and the Node-free taskitty.ps1 (named params -Replace/-BoardId/-BoardName), plus an npm alias taskitty:project-config. Directory defaults to cwd; workspace selection follows the usual precedence (--workspace flag, then ./taskitty.json in cwd, else the API active workspace); replacing an existing config requires explicit opt-in on both client and server side. Docs updated in README.md (Local automation API) and .ai/skills/taskitty/SKILL.md (command list + Workspaces section).
> 
> **Relevant files:** scripts/taskitty/taskitty-launcher.cjs (new cmdProjectConfig, switch case, help text, header usage); scripts/taskitty/taskitty.ps1 (new project-config case, named params, header + action list); package.json (taskitty:project-config alias); README.md; .ai/skills/taskitty/SKILL.md.
> 
> **Verification:** node --check OK; PowerShell parser 0 errors; package.json parses. Live end-to-end against the rebuilt release taskitty-api (the previously running sidecar predated /v1/project-config and returned 404, so it was stopped, rebuilt in ~60s, and restarted): created configs in four temp dirs via Node launcher, npm alias, and PowerShell client; confirmed file contents (databasePath/apiBaseUrl/tokenFile/workspaceRegistry, plus boardId/boardName when requested); re-run without --replace correctly refused with HTTP 400 "set replace to true"; a default-directory run from a folder without taskitty.json linked the API active workspace as documented. No UI changes, so no desktop/webview verification applies.

