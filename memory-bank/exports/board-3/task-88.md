# Task: check if tasks added through the api properly sets the added datetime (id=88)

> Exported from Taskitty at `2026-09-13T12:55:19.109Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-07T15:27:46.695Z

## Description

asdf

## Comments (1)

> **Rainer** — 2026-09-07T23:19:15.471Z
> Verified against code + live API (2026-09-07):
> 
> Code path: the local API has exactly one task-creation route, POST /v1/tasks -> create_task (src-tauri/src/api.rs) -> mutate::add_task_with_author (src-tauri/src/mutate.rs), which sets added_datetime = edited_datetime = last_activity_datetime = now_utc() on INSERT.
> 
> Format: now_utc() (src-tauri/src/db.rs) is chrono Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true), producing exactly the Taskitty format yyyy-MM-ddTHH:mm:ss.fffZ.
> 
> Live check: created a scratch card via POST /v1/tasks; its added_datetime was 2026-09-07T23:18:49.453Z — within ~2ms of the request window and matching ^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$. Scratch card deleted afterwards.
> 
> Conclusion: tasks added through the API do set added_datetime properly (UTC, millisecond precision, correct format). No changes needed.

