# Tech Context — Taskitty (Rust)

## Stack (pinned in root `Cargo.toml` / lockfiles)
- **Rust stable** (`rust-toolchain.toml` at repo root) + `wasm32-unknown-unknown` target.
- **Tauri 2** (+ tauri-build 2): desktop shell; release binaries embed `frontend/dist/`; debug loads from the Trunk dev server (see `src-tauri/tauri.conf.json`).
- **Leptos 0.8.5, CSR features** + leptos-meta; `leptos-shadcn-ui 0.9` (only badge/button/checkbox/input/textarea enabled); `either_of`.
- **Trunk** builds the UI (NOT cargo-leptos). Trunk settings live under `[workspace.metadata.trunk]` in the root Cargo.toml (`target = wasm32-unknown-unknown`, `profile = release`).
- **rusqlite 0.40 (bundled)** — no system SQLite needed; DB at `%APPDATA%\taskitty\taskitty.sqlite`.
- Frontend web deps: wasm-bindgen 0.2, js-sys/web-sys 0.3 (**0.3.104 in lock**), serde-wasm-bindgen 0.6 (deserializes invoke responses), console_log/error hooks.
- `server/`: axum 0.8 + tower-http, serves the dist for browser-only layout work.
- `src-tauri/src/api.rs` + `taskitty-api` binary: an Axum loopback-only automation API. It uses a generated `%APPDATA%\taskitty\api-token` bearer token and the persisted active registered workspace, so the desktop UI is not required.
- **In-app server management**: `src-tauri/src/lib.rs` exposes `api_status` / `api_start` / `api_stop` / `api_token` commands driving a settings overlay (`SettingsOverlay` in `frontend/src/app.rs`, styles in `frontend/style/scss/views/_settings.scss`). The app finds the sidecar next to its own executable (portable/dev layout), records that path at `%APPDATA%\taskitty\api-server-path`, and spawns it detached with PID + log under `%APPDATA%\taskitty\`. The launcher resolves the release binary in order: `TASKITTY_API_EXE`, saved path, Taskitty's installer registry entry (Uninstall DisplayName → InstallLocation / DisplayIcon folder), then local portable/build candidates. All user-facing scripts live in `.agents/skills/taskitty/scripts/`; on Windows `taskitty.ps1`+`taskitty.bat` are Node-free and use the same chain. Use `npm run taskitty:configure-api -- <exe-or-folder>` (or PowerShell `configure`) for a release-only installation; no source checkout or Cargo is required. `tauri.conf.json` deliberately does NOT set `bundle.externalBin`: tauri-build hard-fails when the staged sidecar is missing, which would deadlock a fresh checkout (the sidecar can't be built before tauri's build script passes). Use `npm run bundle-api` (`scripts/copy-api-bin.js`) only if adopting `tauri build` installers.
- **Windows Explorer integration**: project-level `scripts/taskitty-context-menu.ps1 install|uninstall [taskitty.exe]` (not part of the release-user API client folder) resolves the app through an argument, `TASKITTY_APP_EXE`, saved `%APPDATA%\taskitty\taskitty-exe-path`, the installer registry entry, or beside the script. It uses only per-user `HKCU\Software\Classes\SystemFileAssociations\{.sqlite,.taskitty}` keys, leaving Windows defaults untouched, and invokes `taskitty.exe "%1"`. `AppState::default` records its own path to `%APPDATA%\taskitty\taskitty-exe-path`; on a valid file argument it validates the Taskitty schema, makes it active, and persists it in `workspaces.json`.
- **Native voice runtime**: `src-tauri/src/voice.rs` owns in-process `whisper-rs` STT and `kokoro-en` ONNX TTS. Models live under `%APPDATA%\taskitty\models`, outside every workspace database, and are installed only from the explicit Settings action. The WebView converts MediaRecorder output to 16 kHz mono PCM before IPC; native Whisper and Kokoro contexts are cached for the process. `native` is the browser-local default backend while the previous ComfyUI proxy remains opt-in.
- **Voice-command LLM providers**: `src-tauri/src/llm.rs` keeps deterministic local rules as the default and optionally supports Ollama (`/api/chat`, `/api/tags`) or an OpenAI-compatible `/v1` endpoint (`/chat/completions`, `/models`). Provider/model/base URL live in `%APPDATA%\taskitty\voice-llm.json`; API keys use the OS credential store (`keyring`, Windows Credential Manager) and are never returned through IPC. LLM output only populates an editable quick-add draft, and provider failures fall back to local parsing.
- **Board viewport cache**: `AppModel::visible_lists` tracks horizontal viewport columns (scroll event geometry plus 260px overscan). `set_visible_lists` clears resident task prefixes and data-URL covers for non-visible columns, then calls bounded `load_more` for newly visible columns. Keep `.list` headers/drop targets mounted and render a parked note rather than unmounting columns; this preserves the horizontal scroll layout and DnD destinations. In-flight list pages are DROPPED when `list_scroll_gen` (bumped on every real vertical list scroll) changes mid-load — except initial-restore pages (`loaded==0`, target fixed at the column head), which are exempt via pure predicate `page_apply_allowed` in app.rs (card 166): concurrent scrolling can't make them stale, and `schedule_list_scroll_restore` re-applies the remembered position after apply. Load-more pages still drop on scroll; automation that scrolls continuously while a load-more page is in flight must wait for restoration without scrolling first, then walk (see `mountFixtureCard` two-phase pattern in scripts/e2e-tk-ref.js).
- **Critical CSS fallback**: `frontend/style/runtime-overrides.css` is linked after generated `main.min.css` and copied by `copy-dist-css.js`. It duplicates narrow-layout guards from SCSS so a release/dev app stays correct when an environment cannot regenerate minified styles; update both it and the canonical SCSS for critical layout fixes.
- Dev-time JS: Node scripts under `scripts/` (`run-trunk.js`, `copy-dist-css.js`, `e2e-desktop.js`). Tailwind 3 + TypeScript are local devDependencies only (UI is plain CSS).

## Commands (from repo root unless noted)
```sh
npm run check    # cargo check --workspace && wasm-target check of the UI crate
cargo test       # workspace tests; backend suite = cargo test -p taskitty (21 tests, temp SQLite + one live api start/stop lifecycle)
cargo run -p taskitty --bin taskitty-api  # localhost-only board/list/task automation service
npm run dev      # trunk build + copy dist css + cargo run -p taskitty  (desktop app)
npm run build    # release: trunk --release + dist css + cargo build --release -p taskitty
cd frontend && trunk serve --port 3000   # browser-only UI layout work (no IPC)
node scripts/e2e-desktop.js <pass>       # CDP e2e vs the RELEASE exe, WebView2 debug port 9222; PNGs + console logs → test-results/desktop-e2e/<pass>/
```

## Environment quirks (Windows / PowerShell — this machine)
- `cargo` writes progress to stderr; when piped through PowerShell (`2>&1 | …`) the command **exits code 1 even on success** (NativeCommandError). Judge success by output: look for `Finished`, no `error[`, and `test result: ok`.
- npm scripts normalise `NO_COLOR` so Trunk 0.21 doesn't abort when Windows sets e.g. `NO_COLOR=1`; the Trunk hook uses `npx --no-install` (no silent downloads in release).
- `wasm-bindgen-cli` must match the wasm-bindgen version in `Cargo.lock` (`cargo install wasm-bindgen-cli --version <that>`), or the wasm build fails at link time.
- Runtime logs land next to the repo root: `taskitty-debug.log`, `taskitty-out.log`.
- On Windows, do not invoke the `taskitty-api token` Cargo subcommand while the server executable is running: Cargo cannot replace a locked `.exe`. Read the existing `%APPDATA%\taskitty\api-token` file without echoing it, or generate it before starting the service.

## Testing strategy
- **Backend (authoritative)**: unit tests in `src-tauri` against a temp SQLite file cover schema bootstrap, board-graph queries, and mutations — run with `cargo test -p taskitty`. Any new IPC command/mutation should get coverage here.
- `src-tauri/tests/inspect_runtime_db.rs` is an ignored integration helper for poking the real runtime DB.
- **Frontend**: no unit tests (wasm UI); verification is visual (`trunk serve`) and/or the CDP e2e script against the release build.
