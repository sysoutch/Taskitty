# Taskitty (Rust)

> **Status: alpha.** Taskitty is in active development. Back up your workspaces
> before upgrading. See [CONTRIBUTING.md](CONTRIBUTING.md) and
> [SECURITY.md](SECURITY.md).

A Rust re-implementation of Taskitty, a Trello-style kanban board app originally
written in Unity/C#. The goal is full
**database compatibility**: this app opens and saves the exact same
`taskitty.sqlite` files as the original, so you can switch between the two at
any time.

Workspaces are local SQLite files by default and can also live on a PostgreSQL
server: see [docs/postgresql.md](docs/postgresql.md).

![A Taskitty board with lists from Done to High Priority, tasks with tags, milestones, members and due dates](docs/images/board.png)

## Screenshots

The pictures show a made-up demo project ("Pocket Weather"), taken from the
current build.

| Task editor | Dark mode |
| --- | --- |
| ![Task editor with description, checklist progress, dates, members, tags and milestone](docs/images/task-editor.png) | ![The same board in dark mode](docs/images/board-dark.png) |

| Blue theme | Orange theme |
| --- | --- |
| ![The board in the Taskitty Blue theme](docs/images/board-blue.png) | ![The board in the Taskitty Orange theme](docs/images/board-orange.png) |

The theme picker in the title bar also has Purple, Green and Paper, each with a dark mode.

| Calendar | Milestones |
| --- | --- |
| ![Month calendar with start dates, due dates and milestones](docs/images/calendar.png) | ![Milestones grouped by category with progress per milestone](docs/images/milestones.png) |

| Connections | Mind map |
| --- | --- |
| ![Graph of tasks linked by blockers, follow-ups, tags, milestones and people](docs/images/connections.png) | ![Mind map of a release with four branches](docs/images/mind-map.png) |

| Flow chart | Progress report |
| --- | --- |
| ![Flow chart of apps, an API and the services behind it](docs/images/flow-chart.png) | ![Progress report listing finished tasks by version and tag](docs/images/progress-report.png) |

## Workspace layout

| Crate | Path | Purpose |
| ----- | ---- | ------- |
| `taskitty-model` | `model/` | Shared domain layer: one struct per SQLite table (`Board`, `List`, `Task` (card), `Tag`, `Member`, `Checklist`, `Todo`, `Comment`, `Milestone`, `Attachment`, `Note`). Serde in/out. |
| `taskitty` (tauri app) | `src-tauri/` | Tauri 2 desktop shell: SQLite access (`rusqlite`), board load/save queries, and the IPC command surface used by the UI. |
| `taskitty-frontend` | `frontend/` | Leptos UI compiled to wasm with [Trunk](https://trunkrs.dev): board sidebar, kanban columns, card editor (checklists, due dates). Uses Tauri IPC on desktop and a deliberately limited local bridge in browser mode. |
| `server` | `server/` | Optional axum server: serves `frontend/dist/`, supplies active-workspace board reads, and permits same-origin local creation of boards, lists, and tasks. |
| `taskitty-server` | `../taskitty-server/` | Standalone self-hosted Debian deployment: PostgreSQL-backed multi-user API and browser frontend. It is intentionally separate from Taskitty's local SQLite workspace. |

In desktop Settings, the shared workspace service uses account email and password
to obtain a bearer token. The token is kept in the operating system credential
store and is never shown as an input field. While signed out, choose whether
to remember no sign-in details, the email, or the email and password; any
remembered details use the same credential store. Sign out removes the token
while leaving the selected remembered details available for the next sign-in.

The three Integrations settings panels (Voice & AI, Online workspaces, and
Automation API) share a responsive card layout with live service status and
grouped controls. The [settings concept](docs/integrations-settings-concept.png)
shows the visual direction; the implemented controls retain Taskitty's actual
voice, workspace sync, local API, and Android pairing behavior.

Each Settings area also has a secondary, icon-labelled tab strip. It narrows
the visible controls into related groups (for example, Speech, Commands, and
ComfyUI under Voice & AI) while keeping the existing controls mounted, so
switching categories never discards a value currently being edited.

Online workspace sync is presented as a per-workspace control center. **Check
remote**, **Pull remote changes**, and **Push local changes** stay together,
while remote deletion is deliberately isolated behind an advanced danger zone.
The on-disk `online-workspaces` folder is only a legacy local storage location,
not a statement about ownership or authority. **Promote locally** creates a new
named SQLite workspace (for example
`Taskitty-Rust.sqlite`) from a consistent backup and retains the technical cache
as a recovery copy. If that local name already exists, the explicit confirmation
archives the older database beside it with a timestamp; it never deletes it.

### Cline task worker

Open **Settings → Automation → Cline task worker** to associate a registered
workspace with its project directory, then choose the Cline provider and model.
The project must contain `taskitty.json` whose `databasePath` matches that
workspace. The reverse workspace-to-project association is saved in
`workspaces.json` as `project_dirs`; Cline credentials remain in Cline's store.
Taskitty also records this reverse association when **Link this project**
creates a `taskitty.json` from the Workspaces view or local API.
Save settings before using **Run task** (an exact task ID) or **Run next**
(a Doing task, then a High Priority task). Completed, hidden, and on-hold tasks
are skipped.

An optional interval schedule runs in `taskitty-api` while that server is
running, including after the desktop window closes. The first run is due one
interval after enabling it. Scheduled runs require **Auto approve Cline
actions**. One Cline process runs at a time in this API process, with a
one-hour limit; output goes to `automation-worker.log` in Taskitty's data
directory. Automation-worker controls are loopback-only: a paired Android
device cannot edit its settings or start a local coding process, even over
Encrypted TLS. This local guard does not coordinate a separate VS Code Cline
instance or another machine; avoid running those against the same task concurrently.

The authenticated endpoints are `GET/POST /v1/automation/worker` and
`POST /v1/automation/worker/run` with optional `task_id`. Only registered
workspaces and a matching project link are accepted. This project's config
now targets the registered Taskitty online-cache workspace; the previous
`Taskitty-Rust.sqlite` path is suppressed after its online conversion.

### Current entity editing coverage

Desktop Taskitty supports creating, assigning, unassigning, and deleting tags;
tag estimate settings are editable for Outlook. Checklists and checklist items
can be created/deleted, and items can be toggled. Comments can be created and
deleted from the focused comments surface. Milestone categories and milestones
can be created/deleted; milestones can be renamed and toggled done.

Comments can also be edited. This is not yet universal CRUD: renaming checklists or
checklist items, board-level tag administration without opening a card, and
full milestone/category fields are remaining parity work. Browser mode is more
restricted by design: only board/list/task creation is currently granted its
own safe server contract; the editing features above are desktop-only.

Each workspace remembers a **profile** — the member you work as: click the avatar at the bottom of the left rail to pick an existing member or create one (the choice is stored per workspace in `workspaces.json`). Board settings have a **Members** tab that assigns workspace members to a board; comments created from the desktop are attributed to your profile, falling back to the first member when it is unset.

### Native local voice

Task quick-add supports a fully local, Python-free voice path. The desktop app
records 16 kHz mono PCM directly from the selected WebView2 microphone while
retaining a WebM preview for playback, then transcribes the PCM in-process with
`whisper-rs`/whisper.cpp. This avoids depending on post-recording WebM decoding.
Common commands such as "Create a card called Buy milk" are reduced to the
editable title, and optional Kokoro ONNX speech reads back a short confirmation.
The title is still reviewed and sent explicitly; voice input never writes a
card merely because speech recognition guessed a command.

During local transcription, the quick-add panel reports audio preparation,
model loading, and Whisper's inference percentage with elapsed time. **Cancel**
cooperatively interrupts Whisper decoding; a model load already executing inside
whisper.cpp finishes its current load before cancellation takes effect.

Frontend elapsed-time tracking uses the browser-safe `now_ms()` clock:
`std::time::Instant::now()` panics on `wasm32-unknown-unknown`, leaving the
Transcribe button stuck before the native command is dispatched. Run
`node scripts/test-voice-wasm-clock.cjs` to reproduce the old trap and verify
the shared clock in a WebAssembly runtime (requires the Rust WASM target).

Native inference uses a typed atomic cancellation callback to avoid the invalid
closure-pointer cast in `whisper-rs` 0.16.0's `set_abort_callback_safe` helper.
`cargo run -p taskitty --example voice_probe -- --native-command` exercises the
actual native command and its callbacks against the installed model using three
seconds of synthetic silence; it does not measure speech-recognition accuracy.

Voice-command interpretation defaults to deterministic, offline command rules.
**Settings > Voice & AI** can instead opt into a local Ollama server or any
OpenAI-compatible `/v1` endpoint. Taskitty can discover provider models and test
the selected model before use. Non-secret settings are stored in
`%APPDATA%\taskitty\voice-llm.json`; optional API keys are stored in Windows
Credential Manager and are never returned to the WebView. If a selected LLM is
unreachable or returns an invalid title, Taskitty retains the transcript and
falls back to the local rules parser rather than losing the draft.

Native local is the default in **Settings > Voice & AI**. The existing ComfyUI
Whisper workflow remains an opt-in STT backend. Model files are not committed,
bundled, or silently downloaded: **Install native models** explicitly downloads
Whisper `large-v3-turbo`, quantized Kokoro v1.0, and `af_heart` (about 1.7 GB)
into `%APPDATA%\taskitty\models\{whisper,kokoro}`. These device-local files and
preferences do not alter the Unity-compatible SQLite schema.

### Local automation API

`taskitty-api` is a separate, localhost-only HTTP process for scripts and
agents. It uses the persisted active workspace by default, so it works whether
or not the desktop window is running. It binds only to `127.0.0.1:38473` and
requires a generated bearer token stored at `%APPDATA%\taskitty\api-token`.
An optional `workspace` request field is accepted only for a database already
registered in Taskitty's `workspaces.json`; this prevents it from becoming a
generic arbitrary-file SQLite API. The launcher and npm scripts make that
selection first-class: any task action accepts `--workspace <path>` (`-Workspace <path>` in `.agents/skills/taskitty/scripts/taskitty.ps1`), and without the flag they fall back to a `taskitty.json` with `"databasePath"` in the current directory — so each project can declare which Taskitty database documents its work. Without either, calls use the active workspace.

The same tooling generates that config itself: `project-config [directory]` (`npm run taskitty:project-config`) asks the API to write a registry-validated `taskitty.json` into an existing folder (default: the current directory), optionally recording a default documentation board with `--board-id N --board-name "name"` and opting into replacement of an existing file with `--replace`.

Release-user API tooling lives in `.agents/skills/taskitty/scripts/`: the cross-platform
Node launcher (`taskitty-launcher.cjs`, wrapped by `taskitty.bat` /
`taskitty.sh`) and, on Windows, a fully self-contained Node-free client —
`taskitty.ps1` (+ its `taskitty.bat` wrapper). `npm run build` copies these
clients flat beside the release executables in `target/release/`, so a machine
with only the final build can drive every API operation from PowerShell — no
Node, npm, Cargo, or source checkout needed; the clients find `taskitty-api`
beside themselves. The agent skill doc (`SKILL.md`) is deliberately not
bundled: `.agents/skills` ships as its own repository that users download
separately. It is also a full task CLI (boards, add, done, …), so every Taskitty API operation works
from any project with no Cargo or Taskitty source checkout; the PowerShell
client needs nothing installed beyond Windows itself.

Only `start-api` uses server executable resolution (`which` prints exactly what was tried):
`TASKITTY_API_EXE`, then `%APPDATA%\taskitty\api-server-path`
(written by `configure` and by the desktop app when its Settings overlay starts
the API), then Taskitty's installer registry entry — so installed builds are
found wherever they live, even on a fresh machine — finally beside the script
or one folder up for portable layouts. A stale source pointing at a missing
file is skipped; environment values always take precedence over saved paths.

```powershell
# One-time setup for a portable/release install (usually unnecessary once installed).
npm run taskitty:configure-api -- "C:\Program Files\Taskitty\taskitty-api.exe"
# Node-free alternative.
.\.agents\skills\taskitty\scripts\taskitty.ps1 configure "C:\Program Files\Taskitty\taskitty-api.exe"
```

```powershell
# Inside this repo — works on Windows / Linux / macOS
npm run taskitty:start-api        # idempotent; waits until the port is live
npm run taskitty:status           # prints URL + PID when running
npm run taskitty:stop-api         # stops via the recorded PID

# Task commands are HTTP clients only. Start the API explicitly first.
npm run taskitty:boards

# Point task commands at an already-running endpoint by IP address or hostname.
npm run taskitty -- configure-url http://taskitty-host:38473
# Environment override (takes precedence over the saved endpoint):
$env:TASKITTY_API_URL = "http://taskitty-host:38473"

# From any other project (requires Node): absolute path into this repo. Task actions target the
# project's own DB when its root holds a taskitty.json ("databasePath"); --workspace <path> overrides.
node C:/path/to/.agents/skills/taskitty/scripts/taskitty-launcher.cjs start|stop|status|token
node C:/path/to/.agents/skills/taskitty/scripts/taskitty-launcher.cjs boards | board <id>
node C:/path/to/.agents/skills/taskitty/scripts/taskitty-launcher.cjs create-board "Project board" "Optional description"
node C:/path/to/.agents/skills/taskitty/scripts/taskitty-launcher.cjs create-list <board_id> "Backlog"
node C:/path/to/.agents/skills/taskitty/scripts/taskitty-launcher.cjs project-config [directory] [--replace]
node C:/path/to/.agents/skills/taskitty/scripts/taskitty-launcher.cjs delete-board <board_id>
node C:/path/to/.agents/skills/taskitty/scripts/taskitty-launcher.cjs add <list_id> "Task name"
# … or run `help` for the full action list (done/undone/doing/off_doing/on_hold/
# off_on_hold, rename, description, comment/edit_comment/delete_comment, delete)
# Free-text args accept @file to read quotes/newlines from disk.
```

The wrappers (`.agents/skills/taskitty/scripts/taskitty.bat` on Windows,
`.agents/skills/taskitty/scripts/taskitty.sh` on Linux/macOS) forward any action to their
platform launcher; on Windows the same actions also run without Node via
`.agents\skills\taskitty\scripts\taskitty.bat`. The server PID is recorded in
`%APPDATA%\taskitty\api.pid` (or `~/.config/taskitty/`) and output appends to
`api-server.log`. Developers can still point the scripts at a built sidecar
from `target/release`; they never compile or launch Cargo automatically.

**`taskitty` from any directory (Windows):** `npm run taskitty:install-path`
copies the CLI clients to `%LOCALAPPDATA%\Taskitty\bin` and adds that folder to
your *user* PATH (no admin rights). Open a new terminal, then `taskitty status`
or `taskitty start-api` work anywhere; the clients find `taskitty-api.exe`
through the `api-server-path` file the desktop app writes. Re-run after updates
to refresh the copies; `npm run taskitty:uninstall-path` reverts it. The
`taskitty:*` npm scripts themselves resolve the launcher from this repository,
the surrounding suite folder or `~/.agents` (`scripts/taskitty-cli.js`).

**From the desktop app (no Node, no Cargo):** installed users manage the same
server from the settings overlay — gear button at the bottom of the left rail.
It shows live status (URL + PID), a Start/Stop toggle, and the API token with a
copy button. The app locates `taskitty-api` next to its own executable (dev
builds and portable folders ship both side by side in `target/{debug,release}`),
spawns it detached so the server keeps running after Taskitty closes, and uses
the same PID/log paths as the launcher — either surface can start or stop a
server started by the other. Stopping only works for servers that recorded a PID
file; otherwise the overlay tells you to stop it via the tool that started it.

An opt-in **companion endpoint** extends this server to phone/tablet clients on the
same network. It is off by default and never changes the loopback listener; enable it
from the same settings overlay (or by writing `{"enabled": true}` to
`%APPDATA%\taskitty\api-companion.json`, which also accepts `bind_address`/`port`)
and a second listener binds to `0.0.0.0:38474` while the loopback listener stays
untouched. The overlay's transport selector picks between **Plain LAN** (plain HTTP,
fine for a trusted home network) and **Encrypted TLS**: on first TLS enable Taskitty
generates a self-signed certificate at `%APPDATA%\taskitty\api-companion-cert.pem` /
`api-companion-key.pem` (SANs cover `localhost`, `127.0.0.1`, and the machine's primary
LAN IPv4) and serves the endpoint over HTTPS; existing files are preserved, so you can
drop in your own certificate/key at any time by pointing `tls_cert_path`/`tls_key_path`
at them. Incomplete or unreadable TLS material prevents the companion listener
from starting; it never falls back to plain LAN mode. Devices pair once through the QR code / pairing code
shown in Settings (the QR encodes the scheme-aware URL); each paired device gets its own
bearer token that is displayed only on the phone during pairing and is never returned to
the desktop UI or IPC, logged, or written anywhere else. The desktop master token is
rejected by the companion listener, devices can be revoked at any time from Settings, and
offline sync stays opt-in per request via `clientMutationId` / `expectedRevision`. Pairing
codes expire after five minutes and are invalidated after five failed attempts.
API-driven Markdown exports are confined to the registered project's
`memory-bank/exports` folder; arbitrary output paths are rejected. Project
configuration generation is loopback-only, so a paired LAN device cannot create
or replace `taskitty.json` in a desktop project.

**ADB reverse development flow.** While developing the Android app against a desktop
instance on your machine, keep both connected over USB and forward the phone's loopback
to the companion port:

```powershell
adb reverse tcp:38474 tcp:38474   # phone reaches the endpoint at 127.0.0.1:38474
```

The app can then pair against `http://127.0.0.1:38474` (or `https://…` in TLS mode)
without any LAN exposure; remove the rule with `adb reverse --remove-all` when done.
For TLS over ADB, install the self-signed certificate on the device once — Android 7+
requires a user-installed CA for app traffic, so copy `api-companion-cert.pem` to the
phone and add it under *Settings → Security → Install certificates → CA*.

The stock Android companion app supports both transports without any development build:
its network security config also trusts **user-installed CAs**, so installing
`api-companion-cert.pem` under *Settings → Security → Install certificates → CA* is the
only phone-side step for Encrypted TLS pairing, and Plain LAN mode needs no certificate
because the app allows cleartext to user-configured endpoints. Certificate pinning was not
chosen: every desktop mints its own unique self-signed certificate (and `tls_cert_path`
accepts user-supplied ones), so no static pin can ship in an APK; pairing already
authenticates with a one-time code plus per-device bearer tokens.

### Create a project `taskitty.json` from the UI

This is desktop-only: a browser page must not be able to write arbitrary local
files. Open **Workspaces**, select the registered workspace, then use the
folder browser in **Add existing database** to open the project folder. In
**Link this project**, pick the default documentation board and optionally a default author in the section's selectors, then choose **Create taskitty.json here** and confirm.
Taskitty writes a config for that registered workspace with the local API,
token, workspace-registry defaults, and — when boards exist — the selected `boardId`/`boardName`, plus `authorId`/`authorName` when a default author is picked. Replacing an existing config always
requires confirmation.

This repository's config points at the registered Taskitty online-cache
workspace and records board id 3 as this project's default documentation
board and member 1 ("Rainer") as its default author.

After the API has started once, `token` prints the saved client token. It never
executes `taskitty-api`; obtain a missing token from the desktop Settings surface
or by starting the local API first:

```powershell
node C:/path/to/.agents/skills/taskitty/scripts/taskitty-launcher.cjs token
# On Windows without Node: .agents\skills\taskitty\scripts\taskitty.bat token
```

The API intentionally has no CORS configuration and no public-network bind.
All requests use `Authorization: Bearer <token>` and JSON. `POST /v1/boards`
lists board summaries; `POST /v1/boards/{id}` returns the full board graph
(including list and task IDs). Create operations are `POST /v1/boards/create`,
`POST /v1/lists`, and `POST /v1/tasks`; edit/delete operations use
`PATCH`/`DELETE` at `/v1/boards/{id}`, `/v1/lists/{id}`, and `/v1/tasks/{id}`.
Card comments are created with `POST /v1/tasks/{id}/comments` (body `{message}`)
and edited or removed with `PATCH`/`DELETE /v1/comments/{comment_id}`; comment IDs
come from the board graph or the single-task read at `POST /v1/tasks/{id}`, which
also returns the task's list name. Board tags are listed with `POST /v1/boards/{id}/tags`,
created with `POST /v1/tags` (body `{board_id, name, color?}`), and linked to or
unlinked from a card with `POST`/`DELETE /v1/tasks/{id}/tags[/{tag_id}]`. Workspace
members are listed with `POST /v1/members` (avatar BLOBs stripped), created with
`POST /v1/members/create`, and assigned to or removed from a card with
`POST`/`DELETE /v1/tasks/{id}/members[/{member_id}]`, or to a board with
`POST`/`DELETE /v1/boards/{id}/members[/{member_id}]`; the single-task read includes
the card's tags and members. `POST /v1/tasks` and `POST /v1/tasks/{id}/comments` accept an optional
`author_id` (a member of that workspace; unknown ids are rejected) so scripts can attribute work to a profiled member.
Task creation answers with the new `id` plus the server-stamped `added_datetime` (and the matching
`edited_datetime`/`last_activity_datetime`); no request field supplies those dates, so callers read the
creation time off the create response instead of re-reading the task.
`PATCH /v1/tasks/{id}` answers with the same stamped dates: `done_datetime` is present once the card is
done (and `null` when done is turned off), because marking done is stamped server-side too — a request
only asks for `done`/`doing`/`on_hold`. `POST /v1/tasks/<task_id>/move` echoes `done_datetime` and
`last_activity_datetime` as well, since board routing can mark the card done while moving it into the
Done target list.

```powershell
# Read the existing token while the API is running. Alternatively run the
# `token` command above before launching the server.
$token = (Get-Content "$env:APPDATA\taskitty\api-token" -Raw).Trim()
$headers = @{ Authorization = "Bearer $token" }

# Discover board/list IDs, then add a documentation task.
Invoke-RestMethod http://127.0.0.1:38473/v1/boards -Method Post -Headers $headers -ContentType application/json -Body '{}'
Invoke-RestMethod http://127.0.0.1:38473/v1/tasks -Method Post -Headers $headers -ContentType application/json -Body '{"list_id": 42, "name":"Document API integration"}'

# Add a card comment (the returned id addresses PATCH/DELETE /v1/comments/<id>).
Invoke-RestMethod http://127.0.0.1:38473/v1/tasks/<task_id>/comments -Method Post -Headers $headers -ContentType application/json -Body '{"message":"Done via the local API"}'
```

Task edits accept any combination of `name`, `description`, `done`, `hidden`,
and `due_datetime` (an empty due date clears it). Board edits accept `name`
and `description`; list edits accept `name`. API clients should treat a
successful mutation as persisted and refetch the board if they need the new
graph. The standalone process can safely run beside the desktop app; SQLite
connections wait up to five seconds for a writer.

`POST /v1/project-config` writes a project-local `taskitty.json` and returns
`{ "path": "..." }`. Its body takes an existing `directory`, optional registered
`workspace` (the active workspace is used when omitted), optional `author_id` /
`author_name`, and optional `replace`. It refuses to replace an existing file
unless `replace` is explicitly `true`.

Tasks can be moved between lists — including across boards — with
`POST /v1/tasks/<task_id>/move` taking `list_id` and an optional dense
`position` (end of list when omitted). Both affected lists are renumbered and
the target board's workflow routing may update the card's state afterwards.

Moves can cross workspaces: all three move endpoints accept a registered
`target_workspace` — `POST /v1/tasks/<task_id>/move`,
`POST /v1/lists/<list_id>/move` (body `{board_id}`), and
`POST /v1/boards/<board_id>/move` (`target_workspace` required). The item is
copied into the destination database first, then removed from the source: a
task or list travels with its comments, checklists, attachments, tags and
members (a new id in the destination), and a board also carries its lists,
workflow rules — remapped onto the copied lists, disabled when their target
did not travel — and every card. When crossing, `list_id`/`board_id` refer to
items in the *destination* workspace; members are remapped by name and tags
match case-insensitively against the destination board. A `target_workspace`
identical to the source is rejected — use the regular endpoints for
same-workspace moves.

The Unity DDL for all 19 tables, plus the newer `board_member` board-assignment
link table (20 total), is preserved verbatim in
[`src-tauri/src/schema.rs`](src-tauri/src/schema.rs); it runs on every open via
`PRAGMA foreign_keys = ON`, so cascade rules behave exactly like they do for
the original app.

### Tauri backend modules (`src-tauri/src/`)

- `db.rs` — connection lifecycle, schema bootstrap, UTC timestamp helper.
- `schema.rs` — the verbatim Unity DDL (19 tables) plus the `board_member` board-assignment link table.
- `query.rs` — read side: loads a full board graph (lists → tasks → checklists /
  todos / comments / tags / milestones) in one pass and resolves member names.
- `mutate.rs` — write side: create/rename/remove boards & lists, add/move/save/
  delete tasks, toggle done, checklist/todo/comment/tag management. Positions
  are renumbered densely after moves, mirroring Unity's
  `UR_TkWorkspace.UpdateTaskPositions`.
- `xworkspace.rs` — cross-workspace moves: copy-first relocation of a task,
  list or board (with related rows) between two registered databases.
- `lib.rs` — Tauri state (one database per app instance) and all IPC commands.

## Getting started

Requirements: Rust stable with the `wasm32-unknown-unknown` target, [Trunk](https://trunkrs.dev),
and a `wasm-bindgen` CLI whose version matches the one in `Cargo.lock`
(`cargo install wasm-bindgen-cli --version <that>`). The desktop shell also needs
the [Tauri 2 prerequisites](https://tauri.app/start/prerequisites/) (WebView2 on Windows).

On Windows, the native voice-transcription dependency (`whisper-rs`) generates C
bindings during the build and requires LLVM's `libclang.dll`. Install the 64-bit
[LLVM Windows package](https://releases.llvm.org/) and set `LIBCLANG_PATH` to the
directory containing the DLL (normally `C:\Program Files\LLVM\bin`):

```powershell
[Environment]::SetEnvironmentVariable('LIBCLANG_PATH', 'C:\Program Files\LLVM\bin', 'User')
```

Restart VS Code or its integrated terminal after setting the variable. Verify it
with `Test-Path "$env:LIBCLANG_PATH\libclang.dll"`; it must return `True` before
running `npm run build`.

```sh
# type-check everything (native crates + wasm frontend)
cargo check --workspace
npm run check        # adds a wasm-target check of the UI crate

# build the UI bundle, then launch the desktop app (debug)
npm run dev          # alias for dev:desktop; explicitly launches the Tauri `taskitty` binary
npm run dev:desktop  # same desktop workflow, named explicitly

# build the same frontend and open it in a normal browser at http://127.0.0.1:3000
npm run dev:browser

# release binary with the UI embedded
npm run build        # trunk build --release + cargo build --release; also copies the CLI clients beside the exes (scripts/copy-cli-to-release.js)

# backend tests: schema / queries / mutations against a temp SQLite file
cargo test -p taskitty

# Re-serve the existing browser bundle without rebuilding it
npm run serve:browser
```

### Releases

Pushing a version tag publishes a release on GitHub
([`.github/workflows/release.yml`](.github/workflows/release.yml)):

```sh
git tag v0.2.0
git push origin v0.2.0
```

When the workflow has finished, "Taskitty 0.2.0" is under Releases with:

- `Taskitty_0.2.0_x64-setup.exe`: the installer. It installs for the current
  user and needs no administrator rights.
- `Taskitty_0.2.0_x64_portable.zip`: the same files as a folder to unzip.
- `SHA256SUMS.txt`: the checksums of both.

The tag decides the version, so no file has to be edited first. A tag with a
suffix (`v0.2.0-beta.1`) is published as a pre-release. To try the build without
publishing anything, start the workflow by hand (Actions > Release > Run
workflow); its files stay attached to that run for 14 days.

Both downloads carry what a PC without developer tools is missing: the speech
engine's ONNX Runtime DLLs and the Visual C++ runtime DLLs.
[`scripts/package-release.js`](scripts/package-release.js) adds them, refuses to
package when an executable imports a DLL that is neither in the package nor part
of Windows, and starts the packaged API once on a test port. It also runs
locally after `npm run build`. Close Taskitty and its API first, because the
bundler rewrites the built `taskitty.exe`:

```sh
npm run package-release -- 0.2.0   # writes target/release-package/out/
```

The files are not code-signed, so Windows warns about an unknown publisher on
first start. The CLI clients are not part of a release, because
`.agents/skills/taskitty/scripts/` is not in this repository.

Browser mode serves the same WASM/CSS bundle as desktop and reads the active
Taskitty workspace through a localhost-only bridge: board summaries, metadata,
lazy list pages, task details, and lazy-loaded card covers use the same
`AppDb`/`query` code as desktop.
It can also create boards, lists, and tasks through the same mutation layer.
Those three POST routes accept only the local Taskitty page origin
(`127.0.0.1:3000` or `localhost:3000`); the automation bearer token is never
exposed to page JavaScript. Editing, moving, deleting, attachments, workspace
management, and window controls still require desktop until each mutation has a
separately reviewed browser contract.

Large lists are paged as a bounded scroll-position window: a jump to the end
fetches the nearby cards directly instead of reading every earlier page. The
default window is 32 detailed cards and the open board retains at most 192 card
rows across visible lists; list shells and estimated spacers remain mounted so
scrollbars and drag targets stay stable. The next page is prefetched two overscan
bands before the resident page ends; anywhere the unloaded tail crosses the live
viewport, a bounded window of compact card skeletons replaces the otherwise blank
spacer. A 134px compact-card footprint baseline plus per-list scroll anchoring
prevent page arrival from moving the viewport, and lazy page changes do not run
the board-wide focus/offset restoration path. Kanban canvas text selection is
disabled to avoid selection during mouse scrolling and dragging; form fields
and explicit editable content remain selectable. Each list uses a stable,
theme-aware Taskitty scrollbar thumb with explicit pointer capture; the thumb
is independent of changing card rows, so a held mouse drag can pause for a page
load and continue without releasing or losing the gesture. Wheel and trackpad
scrolling still drive the native scroller. Database requests wait until vertical
movement has been idle for 220ms, and responses are discarded if movement
resumes before they apply. A held thumb is rendered from its captured pointer
position and remaps that normalized position against current track/content
geometry, so page-height changes cannot make it drift away from the mouse. Deep
jumps keep the previous bounded page resident until its replacement arrives;
loading cards appear in a viewport overlay that does not affect `scrollHeight`.
The selected position is maintained as normalized full-list progress and
translated both ways through measured resident-card heights; measurements
trigger the same re-anchoring even after the thumb is released, preventing real
card heights from nudging the viewport. Click a list or its scrollbar to focus
it; Page Up, Page Down, Home, and End navigate the focused list without loading
every preceding task.

The separate comments window opens the normal app entrypoint and receives its
card/board context through Tauri's pre-load payload, rather than relying on a
query string in an app-asset URL. This keeps the child window renderable and
closable in desktop builds. Parked-list hints appear only for non-empty lists
when no card filter is active; an empty or filter-hidden list is not described
as waiting to load cards.

If `dev:browser` was already running when you update Taskitty, stop it with
`Ctrl+C` and start it again. The server resolves `frontend/dist` from its own
manifest location, so `http://127.0.0.1:3000/` and generated WASM/CSS paths no
longer depend on the terminal's current directory.

The database is stored in the per-user data directory
(`%APPDATA%\taskitty\taskitty.sqlite` on Windows). To work against an existing
board, copy your Unity `taskitty.sqlite` there (or point a test at it).

### Windows Explorer: Open in Taskitty

The opt-in per-user Explorer command opens a selected `.sqlite` or `.taskitty`
file in Taskitty without changing Windows' default application association or
requiring administrator rights. Start the released desktop app once so it can
record its executable path, then install the command:

```powershell
npm run taskitty:install-context-menu
# Or provide the release executable directly on a first-run machine:
.\scripts\taskitty-context-menu.ps1 install "C:\Program Files\Taskitty\taskitty.exe"

# Remove it later without touching any database or association:
npm run taskitty:uninstall-context-menu
```

Installers can set `TASKITTY_APP_EXE` instead. The command passes the selected
path to Taskitty; the app validates the Unity-compatible schema before adding
it to the registered workspaces and selecting it. Because Windows cannot know
which `.sqlite` files belong to Taskitty, the entry is shown for all `.sqlite`
files but safely rejects unrelated databases.

### Local task links

The browser client recognizes `http://localhost:3000/task=262` (and
`http://localhost:3000/?task=262`) as a request to open task 262 after the
local browser bundle loads. The development server uses port `3000`; a browser
deployment mounted on port 80 may omit that port.

For the desktop app, opt in to a per-user Windows URL handler. It registers
only `taskitty://task/<positive-id>` and does not change any default browser or
file association:

```powershell
npm run taskitty:install-url-protocol
# Then open, for example: taskitty://task/262
npm run taskitty:uninstall-url-protocol
```

The installer resolves the release executable in the same way as the Explorer
command. Taskitty rejects every URI except a strict positive decimal task id.

The npm build scripts normalise `NO_COLOR` for Trunk 0.21, so a Windows
terminal value such as `NO_COLOR=1` cannot abort the build before it starts.
Tailwind 3 is pinned as a local development dependency; the Trunk hook uses
`npx --no-install`, so release builds do not silently download build tools.
Taskitty SCSS is split by concern under `frontend/style/scss/` (`base`,
`layout`, `components`, `board`, and `views`). `npm run css` emits the readable
`frontend/style/main.css` and the runtime `frontend/style/main.min.css`; Tailwind
similarly emits `frontend/style/tailwind.min.css`. No separate `frontend/css/`
asset tree is used.

### Desktop end-to-end regression test

[`scripts/e2e-desktop.js`](scripts/e2e-desktop.js) drives the real release
Tauri/WebView2 app through the Chrome DevTools Protocol. It creates a uniquely
named board, adds a list and card, moves the card between lists and back, opens
the editor, then deletes the card, list, and board. Every transition gets a PNG
and browser console event log under `test-results/desktop-e2e/<pass>/`.

Launch the release executable with WebView2 remote debugging on port 9222, then
run `node scripts/e2e-desktop.js <pass-name>`. Stop and relaunch the executable
before a second pass to cover persistence and restart behavior. The harness
only deletes the uniquely named data it creates.

## Compatibility notes

- Column names are never renamed: model fields map 1-to-1 onto the SQLite
  columns (`position`, `hasDueDate`, ...), so files written by either app stay
  readable by both.
- Datetimes use Taskitty's ISO-8601 UTC format
  (`2026-08-26T12:30:00.000Z`); `NULL` means "no date".
- Attachment BLOBs are now fetched/uploaded/removed over IPC, with image previews
  and an optional selected card cover. Attachment thumbnails,
  and external-link metadata (`filePath`, `assetGUID`) remain unimplemented.
- Attachment file BLOBs are now fetched/uploaded/removed over IPC (card editor).
  The remaining BLOB surfaces — member avatars, attachment thumbnails and link
  metadata (`filePath`, `assetGUID`, card covers) — are modelled but not yet
  used.

## Roadmap / feature parity vs. Unity

The Rust port tracks the original Unity app. Status as of 2026-10:

### Done (model + IPC + UI)
- [x] Extract Unity DDL into Rust (`schema.rs`)
- [x] Shared domain model (`taskitty-model`) — all 20 tables are mapped (Unity's original 19 plus `board_member`), including card recurrence, doing/on-hold/released states and estimated-completion fields even where no UI exists yet
- [x] Tauri shell + full read/write command layer
- [x] Leptos UI: board sidebar, kanban columns, card editor (checklists, due date, done/doing/on-hold states, comments, tags, members, attachments)
- [x] Board drag-and-drop: cards move/reorder between and within lists; column reordering via `move_list`
- [x] Calendar tab — month grid of cards by start/due date (parity with `UR_TkCalendarViewPanel`)
- [x] Milestones tab — categories, milestones with linked-card progress, due badges (`UR_TkMilestonesPanel`, `UR_TkAddMilestones*`); card↔milestone link/unlink is available over IPC
- [x] Progress reporter — Progress report and Changelog use safe rendered Markdown previews; Roadmap is a non-wrapping horizontal timeline whose lanes scroll independently. It opens with completion (`done_datetime`) quarters containing week-labelled task groups; users can choose the completion date field, timeline period, inner task-group period, and chronological direction. Its Markdown source remains editable. All report modes retain board, tag, version, date, upcoming, and hidden-item filters. A compact Filters button opens a grouped dialog with inclusive day, month, or year start/end dates.
- [x] Project Outlook — workspace-wide forecast from Unity's `UR_TkOutlookEditorWindow`: filter board/list/tag and task states, set per-day working hours and days off, tune confidence/buffer assumptions, and receive remaining-work, progress, and projected-completion summaries based on duration-bearing tags. The card editor can create/assign shared board tags and configure each tag’s min/max duration and unit.
- [x] Board card filters — header "Filter" button opens a grouped window for search, dates, people, and organization. It includes tag / member / milestone / version choices, a due-date quick filter (all / overdue / due today), and a hidden-cards & lists toggle. Save/Forget actions persist each board’s filter locally without changing the Unity-compatible database schema (matching logic unit-tested natively). Calendar date markers and board/tag/member scope controls share a separate grouped filter window.
- [x] Bulk board operations — Board-header Bulk list operations moves every card between selected same-board lists while preserving order, and shows/hides selected lists; the card editor can show/hide an individual card. All mutations are covered by backend regression tests.
- [x] Card attachments and covers — editor section with file picker, image previews (magic-byte sniff → data URL), size display, editable name/description/external-link/file-path/asset-GUID metadata, Set/Remove cover, and confirm-remove. Selected image covers render in the board-card header; the DDL allows one link per card, so replacing that attachment clears its cover (native backend tests cover store/replace/remove/cover/metadata)
- [x] Card workflow flags and routing — done / doing / on-hold / released checkboxes in the editor; released stamps `released_datetime`; per-board Workflow routing lets each enabled state move cards to a selected same-board list (with backend validation and native regression coverage)
- [x] Workspace Notes tab — create, edit, and delete free-form notes using the existing Unity-compatible `note` table, with Markdown edit/preview
- [x] Task-detail comment history — existing Unity-compatible card comments and author attribution are displayed in the task details overlay
- [x] Board interaction polish — neutral themed scrollbars, long URL-safe wrapping for card text/editor text, drag-to-edge horizontal board scrolling, and a compact multiline task-title textarea
- [x] Notification toasts — status messages have a manual close button and dismiss automatically after six seconds; a newer message cannot be hidden by an older timeout
- [x] Custom desktop title bar — Tauri chrome provides drag, minimize, maximize/restore, and close controls. Double-clicking the bar and the maximize button share the same toggle; the glyph tracks the returned maximized state.
- [x] Board export — Board-header Export text and Export HTML download the current board locally as readable Markdown or a standalone, escaped HTML document, including lists, card state, and descriptions. Downloads use a connected DOM anchor for WebView2 compatibility and report their result in the status line (native formatter regression-tested)
- [x] Recurrence editor — card details can save enabled daily, weekly, monthly, or yearly recurrence rules, interval, weekday/month selectors, and an optional end date using the Unity-compatible `repeat*` columns
- [x] Request-safe board refresh: stale IPC responses cannot replace the active board
- [x] Creation flows update/open their board immediately instead of depending on a second IPC refresh
- [x] Type-safe reactive board rendering prevents stale loading/empty DOM after board refreshes
- [x] Board data is stored before keyed generations advance, preventing stale graph rebuilds
- [x] Desktop create/move/delete/restart regression harness with screenshots and browser/native logs
- [x] Local authenticated automation API — standalone `taskitty-api` service for board/list/task CRUD; it uses the active registered workspace when the desktop app is closed and rejects unregistered explicit workspace paths
- [x] List date grouping — the Filter panel's "Group by date" section buckets every list's cards by a card date and prints a bucket-head label above the first card of each bucket. Presets (Added by month / week / year, Done by month / week / year, Released by year, Last activity by week) fix field, period and direction in one click; field chips (off, Added, Edited, Last activity, Done, Released, Due, Start), period chips (Day / Week / Month / Quarter / Year) and the "Newest first" toggle customise the same selection. Grouping is ordering-only — `matches()` and the visible-card count stay untouched, so nothing is hidden, and `off` restores the manual list order — while cards inside one bucket keep their hand-placed order. Labels are locale-free ISO buckets (`2026-09`, `2026-W39`, `2026-Q3`) and cards without the selected date share one "No date" bucket; the shared derivation records bucket heads once per list and each card reads its label reactively, so re-grouping an already-mounted column re-labels the cards already on screen (pure helpers unit-tested natively and in the wasm crate)

_The newest parity work (DnD rewrite + calendar/milestones/reporter tabs + card filters + attachments + workflow flags) compiles clean and passes backend + filter unit tests; the live visual pass in the webview is still pending._

### Partial — modelled, not fully usable
- **Themes**: title-bar selector provides the Taskitty family (Taskitty, Blue, Orange, Purple, Green) plus Paper light palettes through shared CSS variables; dark mode is a separate toggle that derives each theme's dark palette from its hue and accent tokens. The selected palette applies to the document root immediately and is restored from browser-local storage on the next launch; it does not alter the Unity-compatible database. The selector is deliberately outside Tauri's native drag-region mechanism and listens to both native `input` and `change`, so choosing an option reaches the reactive state.
- **Transient surfaces and theme accents**: Escape closes explicitly marked native context/popover menus plus settings, card editing, and comments. Clicking outside closes those popovers and every in-app modal/sheet; persistent `details` foldouts stay open while users work. Inner controls stop clicks leaking to their backdrop. The rail logo and primary/action selection accents use per-theme gradient/accent variables rather than a fixed violet, so every theme stays coherent.
- **Compact task editor**: task title, due date, and compact Done/Doing/On hold/Released buttons are immediately available. Description remains open; schedule, tags, members, checklists, move/visibility, and attachments are labeled foldouts with counts/status hints. Attachment BLOBs are fetched only when their foldout opens. Comment history is not duplicated in the form: its Activity row opens the focused comments overlay for composing, pinning, or opening a separate window.
- **Paper theme coverage**: Paper is a full light theme, not merely a light shell. Its final surface layer remaps legacy dark panels in boards, calendar, milestones, reports/roadmap, notes, workspaces, menus, controls, and settings so foreground text remains readable.
- **Select controls**: the shared event-value helper reads inputs, textareas, and native selects. This is required for select-backed UI state such as blog visibility and title-bar themes; previously selects yielded an empty value, causing a chosen blog draft to be sent as the server's public fallback.
- **Blog posts**: the new rail view is separate from existing Notes and the untouched Unity diary. Its desktop workbench fills the entire available content area beside the app sidebar: Markdown source and preview fill the remaining height, while a full-height right publishing sidebar holds post metadata, actions, and connection settings. It also includes a live rendered-preview toggle, word/read-time indicators, public/private/draft visibility, optional scheduled date, optional external cover URL/preview, and local Taskitty draft saving. It uploads posts to the configurable `/api/posts` endpoint. For URageNet (`https://urage.net/api/posts`), it sends HTTP Basic application-password auth plus the Admin-compatible `title`, `content`, `image`, `date`, and `status` JSON fields. Desktop publishing and post listing use the Tauri sidecar, so a blog host's browser CORS policy cannot block a valid request; browser preview retains direct fetch behavior. By default credentials are window-only; users may explicitly save a username or username plus application password in the OS credential vault, scoped to the exact endpoint. The endpoint itself is remembered as non-secret connection settings in the app data folder (`blog-connection.json`), so a restarted app restores the same vault key and the explicit `Load saved` action finds the record it actually saved; passwords still never return automatically. The server echoes its saved status and Taskitty reports a mismatch instead of falsely reporting a draft upload as successful.
- **Native title bar**: drag starts through an explicit Tauri window command on the usable title-bar area, while the theme and window-control group stops propagation so selecting a theme or pressing minimize/maximize/close cannot accidentally drag the window. A resize listener re-queries Tauri maximization state after Windows snap-to-top or drag-restore, keeping the glyph correct; the second press of a double-click is handled as maximize/restore instead of starting a drag.
- **Unity task/list/board context menus**: Lucide three-dot entry points now exist on boards, list headers, and task cards; native right-click opens the same relevant menu. Task right-click stops at the card, so it cannot also invoke the containing list menu. Direct list create/show-hide/remove plus task show-hide/workflow/remove, copy, and bulk checklist/tag removal are wired. An open task menu raises its owning card above sibling hover states. Cards also have bottom quick buttons for details/comments, done, doing, and on-hold. Export and dedicated tags/members/milestones/color/date submenu forms remain incomplete.
- **List movement and desktop drag**: list reorder uses a full title/header drag handle. Dropping a list on a sidebar board moves that list (and its cards) to the destination board; both board orderings are reindexed transactionally. WebView2 uses a pointer-drag fallback (8px threshold + release hit-testing) rather than depending solely on native HTML5 DnD initiation. The board scroller edge-scrolls while dragging through otherwise empty canvas space.
- **Drag feedback and board panning**: an active task/list gets a pointer-following ghost and a single highlighted destination, while local order changes optimistically before the persisted mutation completes. Dragging empty board canvas pans the horizontal list scroller directly; its viewport and scroll bounds are cached for the gesture instead of being queried and remeasured on every pointer move. If a mutation fails, the board is refreshed from SQLite.
- **Viewport-driven board performance**: horizontal scrolling defers lazy column eviction/loading until motion settles, preventing task-vector eviction and a complete board DOM rebuild in the middle of scrollbar frames. Off-screen list rendering uses browser content visibility while list shells remain mounted for stable width and drop targets.
- **Responsive view headers**: board, calendar, milestones, reports, notes, workspaces, and blog headers use compact responsive rows. The board header never switches to a vertical flex column: title, counts, Filter, list creation, and tool shortcuts wrap without manufacturing empty height. At wide desktop sizes Workflow, Bulk, Export text, and Export HTML stay on the main line; below 1200px they move to a visible full-width tool row. Workflow and bulk forms open as floating popovers, so expanding them never pushes the board downward.
- **Card tags**: cards render up to three readable colored tag chips. Stored hex colors are used directly; uncolored or legacy tags receive a stable fallback color.
- **Card state workflow**: `done` / `doing` / `on_hold` / `released` are exposed as editor checkboxes; release stamps `released_datetime`, and board Workflow routing configures each state’s same-board auto-move target. Missing: no release auto-move rule exists in the Unity schema.
- **Recurring tasks**: rule configuration is available in the card editor and persists all Unity `repeat*` columns. Completing a recurring card does not yet create or roll forward a successor card; Unity source inspected for this pass does not define that scheduler either.
- **Members**: card details assigns existing members or creates and assigns a new member. Its Manage members panel edits the Unity-compatible name/description fields, uploads/previews validated image-avatar BLOBs, and deletes a member from every assigned card through the preserved foreign-key cascade. Cards show a capped, overlapping assignee-avatar stack sourced from the existing workspace member cache, retaining paged board-load performance.
- **Empty-board workflow preset**: a board with no lists presents the Unity-compatible **Import lists from preset** action. It creates Done, Doing, High/Normal/Low Priority, Ideas + Nice to have, and On Hold; desktop imports also wire the Done/Doing/On Hold workflow destinations. The prompt disappears as soon as any list exists, preventing duplicate default flows.
- **Default board tags**: a tag-free board offers **Import default tags**, matching Unity’s duration bands from Ultra short through Ultra long plus Feature, Improvement, Bug, visual/audio, technical, and documentation labels. Duration tags retain Unity’s hour estimates for Outlook.
- **Stable lazy columns**: moving horizontally releases off-screen task rows and cover data, but every list keeps the same full-height shell, custom scrollbar geometry, and a bounded card-shaped preview for unloaded cards. This avoids blank columns and disappearing scrollbars without retaining entire long lists in memory.
- **Settings tabs**: the rail Settings overlay now has Automation API and General tabs. Existing API controls remain under Automation; General is a deliberately ready extension point for future application preferences instead of expanding one long modal.
- **Filters**: v1 panel done (tag / member / milestone / version any-of chips, due-date quick filter, hidden toggle) with explicit per-board browser-local Save/Forget state. Saved filters do not travel with the SQLite database by design. The date-grouping section of the same panel is complete (see the Done entry): it shares the saved-filter payload through the existing serde fields and is ordering-only, so it never changes which cards are visible.
- **List colors**: a list's context menu offers preset swatches, a custom color picker and No color; the chosen hex renders as the column's top border (`list.hasColor`/`color`). Hidden cards/lists have show/hide controls and filter support.

### Not started (Unity features without a Rust implementation yet), in rough priority order
1. Attachment extras — thumbnail BLOBs and comment/note attachment surfaces (card attachment/cover and external-link/file-path metadata support are done).
2. Note attachments / richer note modes — basic Notes CRUD is available; attachment links and Unity's diary/brainstorm/painting-style presentation modes are still absent.
3. Undo/redo, keyboard shortcuts, settings persistence.
4. Trello sync parity (`syncWithTrello`, `trello*Id` columns, `importedTask`; `UR_TkTrelloAPI` + local webhook server).
5. Backup manager (database backup/restore).
7. Polish: setup wizard, about dialog, color-chooser components, and replacement of the remaining legacy action glyphs outside the navigation, calendar, workspace, and board-header surfaces with Lucide icons.

### Verify before building — probably out of DB-parity scope
Unity scripts with **no matching table** in the shared 19-table DDL (check where Unity stores this data first): `UR_TkGoal`, `UR_TkMindMapNode`, `UR_TkTaskGO`, timer/stopwatch toolbar, changelog manager. Third-party integrations are treated as out of scope: Outlook editor, WordPress poster, local WebApp server.

## UI design reference

Structural surfaces stay neutral charcoal; violet is reserved for selection and
primary actions, with semantic list and task accents used sparingly.
