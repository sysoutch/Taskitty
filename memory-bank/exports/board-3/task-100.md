# Task: Fix black window regression: Instant::now() panic on wasm startup (id=100)

> Exported from Taskitty at `2026-09-13T12:55:19.109Z`.

- **State:** done, doing
- **List:** Done (id=12)
- **Added:** 2026-09-08T17:44:16.693Z
- **Start:** 2026-09-08T17:30:00Z
- **Due:** 2026-09-08T18:00:00Z
- **Tags:** Bug

## Description

Release app showed a black window after the drag grace-period work: AppModel init called std::time::Instant::now(), which is unimplemented on wasm32-unknown-unknown and panics at runtime (cargo check passes, so it only surfaced in the built app). Replaced with a portable now_ms() helper using js_sys::Date on wasm / SystemTime natively.

## Comments (1)

> **Rainer** — 2026-09-08T17:44:53.935Z
> **Outcome**: Fixed the black-window regression. The app launched but never mounted (body contained only bootstrap scripts) because `AppModel` initialization called `std::time::Instant::now()` for the new `drag_hover_match_at` field — on `wasm32-unknown-unknown` that function is unimplemented and panics at runtime ("time not implemented on this platform"), killing startup before Leptos renders. Captured via CDP console: panic in `taskitty_frontend::main` → black window.
> 
> **Fix**: Added portable `now_ms()` in `frontend/src/app.rs` (`js_sys::Date::now()` under `cfg(target_arch = "wasm32")`, `SystemTime`-based ms otherwise). Changed `drag_hover_match_at` to `RwSignal<u64>` and updated all three usage sites in `frontend/src/board.rs` (row hover, overlay hover, grace-period check now compares elapsed millis against the existing 250ms `BOARD_HOVER_GRACE`).
> 
> **Relevant files**:
> - `frontend/src/app.rs` — `now_ms()` helper; field type + init
> - `frontend/src/board.rs` — import + 3 call sites
> 
> **Verification**:
> - `cargo check -p taskitty-frontend --target wasm32-unknown-unknown` and `cargo check --workspace` both pass.
> - Full release rebuild (css → wasm:release → dist-css → cargo release → CLI copy) completed with no errors; stopped app/API before building per the file-lock rule.
> - Relaunched `target/release/taskitty.exe` with CDP on 9333: page now mounts — `.app` contains `HEADER.window-chrome`, `NAV.app-rail`, `ASIDE.sidebar`, `MAIN.board`; sidebar wordmark (217x73) and sidekitty footer present; General board shows all 7 lists / 65 tasks. Screenshot verified visually (`.tmp_pw/shots/verify-launch.png`).
> - Note: the drag grace-period behavior itself was already user-verified earlier this session ("tested drag, works for now"); this fix only removes the startup panic that change introduced.

