# Taskitty development and task management

Consolidated skill for working on the `taskitty-rust` repository (merged from `general-workflow.md`, `task-management.md`, `taskitty-documentation-task.md`, and the session rules previously in `AGENTS.md`). Use the section that matches what you're doing:

- Session start rules and this repo's task creation/finishing conventions → **Session workflow**
- Building or running the desktop app / WASM frontend → **Building and running**
- Running tests, checks, or rebuilding CSS/icons → **Testing and frontend assets**
- Starting, stopping, tokenizing, or using the local API → **Local API (`taskitty-api`)**
- Creating, updating, commenting on, or deleting tasks in Taskitty → **Task management via npm scripts**
- User asks to record completed work as a Taskitty task → **Recording completed work as a Taskitty task**

## Session workflow

Rules that apply to every session in this repository:

- Add a Taskitty task for the user's prompt: rephrase it into a concise title, add a description with more background information, and add 1 or more tags (create a new tag if no suitable tags are found), then do your work. While working, use **normal comments** (`taskitty:comment`) for progress updates; when you finish, update the task by adding a **finishing comment** — see *Recording completed work as a Taskitty task* for what it must cover.
- If the local API is not running, start it with `npm run taskitty:start-api` before recording work. Use `taskitty:tags`, `taskitty:create-tag`, and `taskitty:tag-task` through the release wrapper; do not skip tags because a command is missing—implement the scoped command first.

## Ground rules

- **Wrapper scripts, never raw HTTP.** Every Taskitty API operation goes through the `taskitty:*` npm scripts, `scripts/taskitty/taskitty-launcher.cjs`, or on Windows without Node via `scripts\taskitty\taskitty.bat`. Never embed raw `curl` / `Invoke-RestMethod` calls in prompts.
- **Token hygiene.** The bearer token lives at `%APPDATA%\taskitty\api-token`. Never print, log, or commit it; keep it out of task titles, descriptions, source control, and chat output.
- **Loopback only.** The API binds to `127.0.0.1:38473` — it is not exposed on the network.
- **Honest verification.** Do not claim visual or runtime verification from compile/test results alone; be explicit about what was actually verified and mention incomplete verification plainly.

## Building and running

```powershell
# Start the desktop app (Tauri)
cargo run -p taskitty

# Build WASM frontend
npm run wasm          # dev build
npm run wasm:release  # release build

# Full development cycle
npm run dev           # builds CSS + WASM, copies dist, runs Tauri

# Release build
npm run build         # full release pipeline
```

## Testing and frontend assets

```powershell
# Run all Rust tests
npm run test          # alias for cargo test --workspace

# Check compilation (fast)
npm run check         # cargo check --workspace + wasm target check

# Frontend assets
npm run css           # compile SCSS via Tailwind/sass
npm run dist-css      # copy built CSS to dist/
npm run icons         # generate app icons (requires Python)
```

## Local API (`taskitty-api`)

The Taskitty local API is a separate binary in the Cargo workspace. Release-user API tooling lives in `scripts/taskitty/`: cross-platform Node launcher `taskitty-launcher.cjs` (wrappers `taskitty.bat` / `taskitty.sh`) and, on Windows, a fully self-contained Node-free client `taskitty.ps1` (+ `taskitty.bat`). Only `start-api` resolves and launches an already-built sidecar via `TASKITTY_API_EXE`, saved `%APPDATA%\taskitty\api-server-path`, Taskitty's installer registry entry, or beside the script (run `which` to see exactly what was tried). Task CRUD is HTTP-only: it calls `TASKITTY_API_URL`, saved `%APPDATA%\taskitty\api-server-url`, or the default loopback endpoint and never launches an executable. The same scripts double as a task CLI (boards, add, done, …), so every Taskitty API operation works from any project; on non-Windows paths CRUD needs only Node 18+ and the shared token file — no Cargo.

Installed desktop users manage the same server from the app's settings overlay (gear button, bottom of the left rail): live status, Start/Stop and token copy — no Node or Cargo needed on their machine. All surfaces share `%APPDATA%\taskitty\api.pid` + log, so a server started by any one is visible to the others.

### Lifecycle (from this repo)

```powershell
npm run taskitty:start-api    # start; idempotent, waits until the port is live
npm run taskitty:status       # running URL + PID, or "not running"
npm run taskitty:stop-api     # stop via the recorded PID
```

### From other projects (Node 18+ required)

Call this repo's launcher by absolute path for **all** actions — lifecycle (`start|stop|status|token`) and tasks (`boards`, `board <id>`, `add <list_id> "Task name"`, …):

```powershell
node C:/Files/github/taskitty-rust/scripts/taskitty/taskitty-launcher.cjs start|stop|status|token
node C:/Files/github/taskitty-rust/scripts/taskitty/taskitty-launcher.cjs boards | board <id>
node C:/Files/github/taskitty-rust/scripts/taskitty/taskitty-launcher.cjs add <list_id> "Task name"
# Run `help` on the launcher for the full CRUD list; free-text args accept @file.
# Windows without Node: scripts\taskitty\taskitty.bat forwards any action to taskitty.ps1 (same actions).
```

### Token

- Read `%APPDATA%\taskitty\api-token` without printing it (see Ground rules).
- If it does not exist yet, start the local API once (it generates the token) or copy it from the desktop Settings surface. `token` only reads the saved token and never executes the API binary.

### Workspaces

The API defaults to Taskitty's persisted active workspace. Supply a `workspace` field only when it is already registered in the desktop workspace selector; arbitrary database paths are intentionally rejected.

**Project-local database:** this repository declares its task documentation database in `taskitty.json` at the repo root (currently the registered `%APPDATA%\\taskitty\\Taskitty-Rust.sqlite` workspace). When documenting work on *this* project, target that database — not whatever workspace happens to be active globally. The npm scripts and launcher do this automatically when run from the project root (they read `./taskitty.json`'s `databasePath`) and accept an explicit override on any task action: `--workspace <path>` (`npm run taskitty:add -- 12 "Task name" --workspace C:\other\project.sqlite`; `-Workspace <path>` in `scripts/taskitty/taskitty.ps1`). Raw API request bodies take the same optional `"workspace": "<registered path>"` field. Precedence: explicit flag → cwd `taskitty.json` → the API's persisted active workspace. Generated configs also record `"boardId"` and `"boardName"` for the selected default documentation board; when run from a project root that has such a config, the launcher's `tags`, `create-tag` and `board` actions (and the npm scripts) default to it when no id is passed — so no guessing from `taskitty:boards` is needed. An explicit numeric id always wins (`taskitty:tags -- 1`), and an explicit `--workspace`/`-Workspace` override never inherits another project's board, because ids are per-workspace.

**Generate project config in the desktop UI:** in **Workspaces**, select the workspace, navigate to the project folder with the existing **Add existing database** folder browser, pick the project's default documentation board in the section's selector, then use **Link this project → Create taskitty.json here** (the config records it as `boardId`/`boardName`). Native confirmation is required for creation and replacement. This deliberately is not offered in browser mode: only desktop has the constrained, registry-validated filesystem command.

## Task management via npm scripts

Use these rules when creating, updating, or managing tasks in the Taskitty desktop app. Prerequisites: the API must already be running (`npm run taskitty:start-api` for a local sidecar, or an endpoint configured with `configure-url` / `TASKITTY_API_URL`) and the token available (see **Local API**). All npm scripts call `scripts/taskitty/taskitty-launcher.cjs` (Node 18+, cross-platform — also the entry point from other projects); it handles auth, URL construction, and JSON serialization automatically. On Windows without Node, `scripts\taskitty\taskitty.bat` / `taskitty.ps1` are a self-contained equivalent with the same actions.

All Taskitty API operations should go through the wrapper script:

```powershell
# From this repository root:
npm run taskitty:add -- <list_id> "Task name"       # create a task in a list
npm run taskitty:done -- <task_id>                  # mark done (auto-moves if workflow rule set)
npm run taskitty:undone -- <task_id>                # unmark done (does NOT move the card back)
npm run taskitty:doing -- <task_id>                 # mark doing (auto-moves if workflow rule set)
npm run taskitty:off_doing -- <task_id>             # unmark doing
npm run taskitty:on_hold -- <task_id>               # mark on hold (auto-moves if workflow rule set)
npm run taskitty:off_on_hold -- <task_id>           # unmark on hold
npm run taskitty:description -- <task_id> "<markdown description>"
npm run taskitty:rename -- <task_id> "New name"
npm run taskitty:delete -- <task_id>                # permanently delete a task
npm run taskitty:comment -- <task_id> "<text>"      # add a card comment (prints its id)
npm run taskitty:edit_comment -- <comment_id> "<new text>"  # edit a comment message
npm run taskitty:delete_comment -- <comment_id>     # delete a comment
npm run taskitty:attach -- <task_id> <file>         # upload file and set it as the card cover
npm run taskitty:comment-attach -- <comment_id> <file> # upload file onto an existing comment
npm run taskitty:tags -- <board_id>                 # list board tags
npm run taskitty:create-tag -- <board_id> "name" [#rrggbb]
npm run taskitty:tag-task -- <task_id> <tag_id>     # assign tag to task
npm run taskitty:boards                             # list all boards
npm run taskitty:create-board -- "Project board" "Optional description"
npm run taskitty:create-list -- <board_id> "Backlog"
npm run taskitty:delete-board -- <board_id>
npm run taskitty:board -- <board_id>                # show board details + lists
npm run taskitty:task -- <task_id>                  # show one task incl. its comment ids
npm run taskitty:health                             # check API is reachable
```

Free-text arguments (`add`, `rename`, `description`, comments) accept `@<path>` to read the value from a file — use this on Windows when text contains quotes or newlines that npm/PowerShell would mangle.

### Screenshot-driven UI review requests

When asked to review or improve views from screenshots, first capture each requested real view (exclude any view the user explicitly says is already fine). Create one tagged Taskitty card per captured view, attach the current capture with `taskitty:attach` so it becomes the card cover, and add a concise task description. Generate a separate proposed visual reference for each view when requested; after implementing the code-native UI changes, add a comment explaining the direction and attach that proposed image with `taskitty:comment-attach`. Do not substitute generated mockups for real UI verification: rebuild and recapture the running desktop/browser surface after styling changes.

**Workspace selection:** every task action accepts `--workspace <path>` (anywhere in the argument list, also after npm's `--`) to target one registered database; without it, a `taskitty.json` with `"databasePath"` in the current directory is used as the project default — which is why running from the project root needs no extra flags.

### Workflow routing (auto-move) behavior

When a board has workflow rules configured (Board settings → "Workflow routing"), the **API respects them**, matching the desktop app:

- Marking a task **done** / **doing** / **on hold** moves it to the end of the configured target list when the rule is enabled.
- Turning a flag **off** (`undone`, `off_doing`, `off_on_hold`) never moves the card back — same as the desktop app.

Always refetch the board (`npm run taskitty:board -- <id>`) after marking done/doing/on-hold when placement matters, so you can see where the card actually landed.

### Creating a task

1. Run `npm run taskitty:boards` to see available boards.
2. Run `npm run taskitty:board -- <id>` to list the lists within a board.
3. Ask the user which list to use if no obvious choice exists.
4. Create the task with `npm run taskitty:add -- <list_id> "<name>"`.
5. Add a description with `npm run taskitty:description -- <task_id> "<markdown>"`.

### Updating a task

All update actions are covered by the command list above (done/doing/on-hold flags, rename, description, delete). For comments: add one with `taskitty:comment`; edit or delete it with `taskitty:edit_comment` / `taskitty:delete_comment`, getting comment ids from `npm run taskitty:task -- <task_id>` or the board graph.

## Recording completed work as a Taskitty task

Use this section only when a user asks to record completed work as a Taskitty task. Do not create a task merely because work was performed.

Target the database declared in `taskitty.json` at this repository's root — see **Local API → Workspaces**.

1. **API running + token available**: `npm run taskitty:start-api` from this repo (idempotent), or from another project via `node <path-to-taskitty-rust>/scripts/taskitty/taskitty-launcher.cjs start`. The desktop Taskitty application does not need to be open; the API may run as a background process. Generate the token **before** starting on Windows — see **Local API → Token**.
2. Run `npm run taskitty:boards` to see available boards, then `npm run taskitty:board -- <id>` on the target board to discover list IDs. Ask the user which board/list to use if no sensible documentation list is obvious.
3. Create the task with `npm run taskitty:add -- <list_id> "<concise title>"`. The script prints the new task ID.
4. Record the completion summary as a **finishing comment** with `npm run taskitty:comment -- <task_id> "<markdown>"` (use an `@file` payload when the text has quotes or newlines; keep normal comments for progress updates while work is in flight) covering:
   - **Outcome**: what was accomplished
   - **Relevant files**: which files were created or modified
   - **Verification**: what was actually verified (compile, test, API response, etc.)

   Set a description with `npm run taskitty:description` only when the card needs standing reference info.
5. Mark the card done: `npm run taskitty:done -- <task_id>`.
6. Refetch the board after creating/updating the task when its resulting ID or placement matters, and state any incomplete verification plainly (see Ground rules).
