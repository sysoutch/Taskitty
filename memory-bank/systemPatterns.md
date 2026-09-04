# System Patterns — Taskitty (Rust)

## Architecture & data flow
```
Leptos UI (frontend/, wasm, Trunk-built)
  └─ ipc.rs: `pub async fn <cmd>(args) -> Result<T, String>` wrappers
       └─ tauri::invoke + serde-wasm-bindgen (JsValue → T)
            └─ src-tauri/src/lib.rs: #[tauri::command] fns + app state (one DB per instance)
                 ├─ query.rs   — board-graph reads (single pass, member names resolved)
                 ├─ mutate.rs  — writes; dense position renumber after moves (Unity parity)
                 └─ db.rs / schema.rs — rusqlite lifecycle, verbatim Unity DDL (19 tables), UTC helper
```
- DB file: `%APPDATA%\taskitty\taskitty.sqlite` (Windows). `PRAGMA foreign_keys = ON` per open.
- **Automation API**: `src-tauri/src/api.rs` is shared by the `taskitty-api` binary and exposes local board/list/task CRUD over Axum. It only binds loopback, requires the generated `%APPDATA%\taskitty\api-token` bearer token, and resolves the active `workspaces.json` entry by default. Never widen this to arbitrary DB paths or public interfaces without explicit user direction.
- In a plain browser (`trunk serve`, axum `server/`) there is **no IPC** — layout work only; commands just fail into the status line.

## Frontend structure (`frontend/src/`)
| File | Role |
| ---- | ---- |
| `main.rs` | Sets up console hooks, mounts `<App/>`. |
| `app.rs` | `MainView` enum (Boards/Calendar/Milestones/Report), left rail buttons, status line, and **`AppModel`** — the central state struct. Also shared helpers: `confirm`, `event_target_value`, `set_status`. App-root click/key handlers dismiss native `details` popovers (outside/Escape) and Escape clears transient overlay state. Board switching restores `board.rs::load_saved_filter(id)` from browser-local storage. |
| `board.rs` | Kanban area + all HTML5 drag-and-drop handlers (cards & lists). |
| `editor.rs` | `TaskEditorOverlay` modal uses progressive-disclosure foldouts: title/due/workflow buttons are immediate; description, recurrence, tags, members, checklists, move/visibility, and attachments are compact sections; comments open the focused overlay. It also supports shared board tags with Project Outlook duration estimates, member assign/create/unassign plus name/description/avatar-image management, and file attachments/previews. |
| `calendar.rs`, `milestones.rs`, `report.rs` | The three parity tabs. Each exposes one `pub fn <X>Area(m: AppModel) -> impl IntoView`. |
| `ipc.rs` | ~50 async IPC wrappers (boards CRUD plus `save_board_workflow_rules`; lists add/rename/remove/visibility/`move_list`/`move_all_tasks`; tasks add/save/delete/visibility/toggle_done/doing/on_hold/move_task; checklists/todos; comments; tags; members including `save_member`/`remove_member`/`save_member_avatar`; milestones category+item CRUD + card link/unlink; attachments list/add/remove; `calendar_tasks(from, to)`; `get_report_tasks()`). Also `open_board_raw` (raw JsValue for debugging) and `dbg_log`. |
| `style/scss/` | Taskitty SCSS source split into base, layout, components, board, and views partials. `npm run css` emits `style/main.css` and runtime `style/main.min.css`; the Tailwind hook emits `style/tailwind.min.css` in that same folder. |

## Key patterns to follow
- **AppModel is `Copy`** — it's a bundle of `RwSignal<T>` fields (boards, selected board id, open `Option<Board>`, per-column draft texts, `dragging_task: Option<i64>`, rename target/text, editor state, status…). Clone it freely into closures; pass by value to view fns.
- **One area fn per tab** returns `impl IntoView`; sub-components return `AnyView` (`.into_any()` on the `view!`).
- **Mutation flow**: UI handler → `spawn_local(async move { ipc::<cmd>(…).await })` → set status on error → refetch what changed. Native dialogs: `web_sys::window()?.prompt_with_message(..)` for renames, `confirm(..)` helper (wraps window.confirm) for deletes.
- **DnD**: cards drag via native HTML5 DnD with the dragged task id in `AppModel::dragging_task`; drop targets are lists and individual cards (insert-before); empty columns accept drops; list reordering uses `ipc::move_list(list_id, before_list_id)`.

## Leptos / js-sys gotchas (learned 2026-08-27 — read before touching UI code)
Pinned stack: **leptos 0.8.5 (CSR)**, **js-sys/web-sys 0.3.104**, wasm-bindgen 0.2 (keep `wasm-bindgen-cli` on the Cargo.lock version).

1. `js_sys::Date` getters return **u32** (`get_full_year`, `get_month`, `get_date`, `get_day`). JS month index is 0-based → calendar "mon" = `get_month() + 1`.
2. There is **no 3-arg `Date::new(y, m, d)`** in this version — use `js_sys::Date::new_with_year_month_day(year: u32, month: i32, day: i32)` (day `0` of next month = last day; for weekday use `get_day()` and convert 0=Sun → Mon-first with `(d + 6) % 7`).
3. `web_sys::Window::prompt_with_message` returns **`Result<Option<String>, JsValue>`** — handle with `.ok().flatten()`.
4. In this Leptos version, write signals are **not callable as functions**: use `sig.set(v)` (direct call gives E0618).
5. Inside `view!`, raw text between tags is parsed as Rust tokens: **non-ASCII chars break the build** ("unknown start of token"). Wrap such strings in `{ "…".to_string() }` (use `\u{2014}` etc.); plain ASCII words are fine, quoted expressions always safe.
6. `if/else` child branches must be the same concrete type — make both `.into_any()` (`AnyView`). Empty branch: `view! { <span></span> }.into_any()`.
7. **Borrowed data must not escape into `AnyView`** (E0521): closures inside `view!` (`on:click=move |_| …`, and accessors like `prop:checked=expr`) capture whatever they touch. If a fn takes `&ModelItem`, clone owned locals *before* the `view!`; `FnMut` click handlers must `.clone()` per invocation (E0507 on captured non-Copy values).
8. Style: area/component fns are intentionally PascalCase (`non_snake_case` warnings are expected and match existing code — do not "fix" them to snake_case).
9. **Multi-line attribute values in `view!`**: when an event handler takes a block value, write *each attribute on its own line* and close the tag with `/>` or `>` (see the checkbox in `milestones.rs`). Cramping `<input type="checkbox" prop:checked=x on:click=move |_| { … }` onto one line fails macro parsing ("invalid tag name or attribute key", "open tag has no corresponding close tag").
10. **No nested ownership-moving reactive closures**: a `move ||` sub-closure that moves an owned value into itself, created *inside* another reactive `move ||` block, makes the outer one `FnOnce` → E0525 ("expected FnMut… only implements FnOnce"). Instead let the parent container re-run on the same signal and compute at build time (pattern used for board card filters in `board.rs`: lists container reads `m.card_filter`, columns rebuild).
11. **wasm-bindgen 0.2.1xx closures**: owned closures are now `ScopedClosure<'static, T>` (`js_sys::Closure` re-export is a *private* alias → E0603; use `wasm_bindgen::closure::Closure`), web-sys event setters take **`Option<&js_sys::Function>`** (not trait objects) and there is no `unchecked_into_func`. Avoid the whole area: for one-shot DOM reads prefer promise APIs — e.g. file picker bytes via `file.array_buffer()` (`Blob` feature) + `wasm_bindgen_futures::JsFuture`, then `js_sys::Uint8Array::new(&buf).to_vec()`.
12. **web-sys 0.3.104 FileReader** (if you must use it): `result()` returns `Result<JsValue, JsValue>`, and arming `set_onloadend` from a dropped Rust closure is unsafe — the promise path above sidesteps both issues.
13. **SQLite rowid reuse**: the Unity DDL has no `AUTOINCREMENT`, so after deleting max(rowid) a fresh INSERT reuses that id (an attachment replaced on a card can get the same id it had before). Tests must assert content/counts, not "ids differ across replace".
