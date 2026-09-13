# Task: Capture and improve non-board views (id=16)

> Exported from Taskitty at `2026-09-13T12:55:19.109Z`.

- **State:** done, doing
- **List:** Done (id=12)
- **Added:** 2026-09-02T23:22:10.283Z
- **Tags:** UI review

## Description

Capture each non-board Taskitty view, attach the current screenshot as the card cover, generate a proposed visual direction, implement the approved in-code UI improvements, and attach the resulting image to a task comment. Add missing API attachment endpoints and wrapper support first.

## Comments (2)

> **unknown** — 2026-09-02T23:22:21.736Z
> Progress: found that the local Taskitty API/launcher supports task comments but not file attachments. Implementing that capability before taking the review captures, so task covers and comment attachments remain API-backed.

> **unknown** — 2026-09-02T23:38:48.014Z
> Outcome: captured Calendar, Milestones, Mind map, Flowchart, Progress report, Project Outlook, Notes, Blog posts, Workspaces, and Settings; created review tasks 17-26 with screenshot covers and generated-reference comment attachments. Added API-backed task/comment uploads plus wrapper commands, a read-only desktop capture mode, and shared non-board view styling. Relevant files: src-tauri/src/api.rs, src-tauri/src/mutate.rs, scripts/taskitty/taskitty-launcher.cjs, scripts/taskitty/taskitty.ps1, scripts/e2e-desktop.js, frontend/style/scss/views/_reports.scss, .ai/skills/taskitty/SKILL.md. Verification: real pre-change desktop capture completed with no browser events; CSS/dist build, launcher syntax, API cargo check, and live attachment uploads passed. The updated CSS has not yet been rebuilt into and recaptured from a new desktop executable.

