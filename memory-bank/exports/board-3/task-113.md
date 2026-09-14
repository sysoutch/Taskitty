# Task: Local server status: gray when not running, red on error (id=113)

> Exported from Taskitty at `2026-09-14T18:06:33.790Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-09T15:19:18.269Z
- **Start:** 2026-09-09T00:00:00.000Z
- **Due:** 2026-09-09T23:59:59.000Z
- **Tags:** UI review, Bug
- **Members:** @Rainer

## Description

User feedback on the Settings â†’ Automation "Local server" card (screenshot attached in chat): the status pill renders green-tinted even when the server is **Stopped**, which reads as healthy. Requirements:

1. Server not running â†’ the pill/dot/text should be **gray** (neutral, clearly inactive).
2. Any error (status check failed, start failed, stop failed) â†’ the pill turns **red** and the STATUS row shows the error message in red.
3. Running keeps the existing green "Connected" state.

Scope: `frontend/src/app.rs` (SettingsOverlay server card + a local error signal for api_status/api_start/api_stop failures) and `frontend/style/scss/views/_settings.scss` (state-based pill classes). No backend changes â€” errors already surface as Err from the IPC commands; they just were never shown in this card.

## Comments (1)

> **Rainer** — 2026-09-09T15:35:09.520Z
> **Outcome:** The Settings â†’ Automation "Local server" status pill now reflects real state: gray "Stopped" when the server is not running, green "Connected" while it runs, and red "Error" whenever a status check / start / stop fails â€” with the failure message shown in red in the STATUS row. Previously the pill was always green-tinted (even for "Stopped") and errors only flashed briefly in the global status bar.
> 
> **Relevant files:**
> - `frontend/src/app.rs` â€” SettingsOverlay: new `server_error` signal; `api_status`/`api_start`/`api_stop` failures route into it (cleared on success); three-state pill/dot/STATUS rendering; URL line falls back to "status unavailable" when the status check failed.
> - `frontend/style/scss/views/_settings.scss` â€” `.api-status` is now state-based: default gray, `.on` green, `.error` red; neutral-gray `.api-dot` with new `.api-dot.err`; red `strong.error` for the STATUS row message.
> - `frontend/src/ipc.rs` â€” added `js_err_brief()` one-line JS error formatter (the old Debug format embedded full JavaScript stack traces in UI strings) and an early clean "desktop-only" message when `__TAURI__` is absent, so browser previews show a readable red state instead of a stack dump.
> 
> **Verification:** `cargo check -p taskitty-frontend --target wasm32-unknown-unknown` passes; all 49 frontend unit tests pass; CSS + wasm rebuilt and dist restored (`npm run css`, `npm run wasm`, `npm run dist-css`). Live browser verification at http://127.0.0.1:3000 (Settings â†’ Automation): error state renders end-to-end â€” red "Error" pill, red STATUS message with the clean one-line text; computed styles for all three states confirmed theme tokens (off â†’ `--text-soft` + neutral gray dot, on â†’ #2f9e44 success, error â†’ #d6455c danger); zero console errors. Desktop start/stop paths were not exercised live (needs the Tauri shell) â€” they share the same signal flow verified in browser; a desktop release rebuild is needed for the change to appear in the running app.

