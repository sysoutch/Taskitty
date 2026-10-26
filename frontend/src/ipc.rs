//! Thin async wrappers over Tauri v2's JS IPC bridge
//! (`window.__TAURI__.core.invoke`).
//!
//! Naming rules (verified against `tauri-macros` 2.6.x):
//! - Command names are the **exact Rust function name**: `list_boards`,
//!   `create_board`, ... no case conversion on lookup.
//! - Top-level argument keys are the **camelCase** form of the Rust parameter
//!   name (`board_id` → `boardId`). Single-word parameters are unchanged.
//! - Nested objects (e.g. a whole [`Task`] for `save_task`) use the serde field
//!   names from `taskitty-model` verbatim — those are snake_case on purpose so
//!   they mirror the SQLite columns.

use js_sys::{Function, Object};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{Map, Value};
use taskitty_model::{
    Attachment, Board, CalendarTask, CardFilter, FlowChart, List, MediaItem, MentionEntry, Member, Milestone,
    MilestoneCategory, MindMapThought, Note, OutlookTask, ReportTask, Tag, Task, TemplateCategory,
};
use wasm_bindgen::{prelude::*, JsCast};
use wasm_bindgen_futures::JsFuture;

pub use crate::backend::is_tauri;
use crate::backend::{
    delete as browser_delete, get as browser_get, post as browser_post, put as browser_put,
};

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlogCredentialStatus {
    pub username: Option<String>,
    pub has_application_password: bool,
    pub remember_mode: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedBlogCredentials {
    pub username: String,
    pub application_password: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlogPublishResult {
    pub slug: Option<String>,
    pub status: String,
}

/// Converts a `serde_json` value into the matching JS value. Tauri's invoke
/// expects its arguments as a plain JSON object in the payload.
fn to_js(v: &Value) -> JsValue {
    match v {
        Value::Null => JsValue::NULL,
        Value::Bool(b) => JsValue::from(*b),
        Value::String(s) => JsValue::from_str(s),
        // IMPORTANT: always emit a plain JS *number* (f64) here.
        // wasm-bindgen >= 0.2.1xx converts `JsValue::from(i64/u64)` into a JS
        // **BigInt**, and Tauri's IPC bridge stringifies invoke args with
        // JSON.stringify — which throws "Do not know how to serialize a
        // BigInt" the moment any id crosses over (breaking every command that
        // takes an i64, e.g. `open_board`). All ids in this app are SQLite
        // rowids, far below 2^53, so f64 round-trips them exactly.
        Value::Number(n) => JsValue::from_f64(n.as_f64().unwrap_or(0.0)),
        Value::Array(items) => {
            let arr = js_sys::Array::new();
            for item in items {
                arr.push(&to_js(item));
            }
            JsValue::from(arr)
        }
        Value::Object(map) => {
            let obj = Object::new();
            for (k, v) in map {
                let _ =
                    js_sys::Reflect::set(&JsValue::from(&obj), &JsValue::from_str(k), &to_js(v));
            }
            JsValue::from(obj)
        }
    }
}

fn one(key: &str, value: Value) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert(key.to_string(), value);
    m
}

/// Dispatches a Tauri command and returns the **raw** resolved JS value.
async fn call_raw(cmd: &str, args: Map<String, Value>) -> Result<JsValue, String> {
    let window = web_sys::window().ok_or_else(|| "no window available".to_string())?;
    let w = JsValue::from(&window);

    let tauri = js_sys::Reflect::get(&w, &JsValue::from_str("__TAURI__"))
        .map_err(|e| format!("not running inside Tauri ({})", js_err_brief(&e)))?;
    if tauri.is_undefined() || tauri.is_null() {
        // Browser preview: the local server is managed by the desktop shell only.
        return Err(
            "not running inside Tauri — local server controls are desktop-only".to_string(),
        );
    }
    let core = js_sys::Reflect::get(&tauri, &"core".into())
        .map_err(|e| format!("Tauri IPC unavailable: {}", js_err_brief(&e)))?;
    let invoke_fn: Function = match js_sys::Reflect::get(&core, &"invoke".into()) {
        Ok(v) => v
            .dyn_into::<Function>()
            .map_err(|_| "__TAURI__.core.invoke is not a function".to_string())?,
        Err(e) => return Err(format!("Tauri IPC unavailable: {}", js_err_brief(&e))),
    };

    let promise = invoke_fn
        .call2(&core, &JsValue::from_str(cmd), &to_js(&Value::Object(args)))
        .map_err(|e| format!("invoke(\"{cmd}\") failed to dispatch: {}", err_to_msg(&e)))?;

    // Tauri's `invoke` resolves with a JS promise — bridge it into a Rust future.
    let p: js_sys::Promise = promise.unchecked_into();
    match JsFuture::from(p).await {
        Ok(res) => Ok(res),
        Err(e) => Err(err_to_msg(&e)),
    }
}

/// Calls a Tauri command and deserialises the resolved JSON into `T`.
async fn invoke<T: DeserializeOwned>(cmd: &str, args: Map<String, Value>) -> Result<T, String> {
    let res = call_raw(cmd, args).await?;
    if res.is_undefined() || res.is_null() {
        // Commands returning `()` resolve with undefined.
        serde_json::from_value(Value::Null).map_err(|e| e.to_string())
    } else {
        serde_wasm_bindgen::from_value::<T>(res)
            .map_err(|e| format!("bad response from \"{cmd}\": {e}"))
    }
}

/// TEMP diagnostic: the raw `open_board` payload, before deserialization.
pub async fn open_board_raw(board_id: i64) -> Result<JsValue, String> {
    call_raw("open_board", one("boardId", serde_json::json!(board_id))).await
}

/// TEMP diagnostic: forwards a message to the Rust-side terminal (eprintln).
pub async fn dbg_log(msg: &str) {
    let _ = invoke::<()>("dbg_log", one("msg", Value::String(msg.to_string()))).await;
}

fn err_to_msg(e: &JsValue) -> String {
    if e.is_string() {
        e.as_string().unwrap_or_default()
    } else {
        js_err_brief(e)
    }
}

/// One-line summary of a JS error value. `JsValue`'s Debug format embeds the full
/// JavaScript stack trace, which is useless in UI status lines — prefer the
/// error's own `message` when it exists.
fn js_err_brief(e: &JsValue) -> String {
    if let Some(s) = e.as_string() {
        return s;
    }
    if let Ok(msg) = js_sys::Reflect::get(e, &"message".into()) {
        if let Some(s) = msg.as_string().filter(|s| !s.is_empty()) {
            return s;
        }
    }
    format!("{e:?}")
}

// ---------------------------------------------------------------------------
// Typed wrappers — one per command registered in src-tauri/src/lib.rs.
// Keep these in lockstep with the backend (names, keys, types).
// ---------------------------------------------------------------------------

/// `list_boards()` → sidebar summaries.
pub async fn list_boards() -> Result<Vec<Board>, String> {
    if !is_tauri() {
        return browser_get("/browser-api/boards").await;
    }
    invoke("list_boards", Map::new()).await
}

/// Latest task activity in the active workspace. Desktop-only callers use this
/// cheap marker to notice MCP/API changes while the board is idle.
pub async fn workspace_activity_stamp() -> Result<String, String> {
    if !is_tauri() {
        return Ok(String::new());
    }
    invoke("workspace_activity_stamp", Map::new()).await
}

/// `open_board(boardId)` → the full board graph (lists → tasks → ...). Kept for
/// small boards and diagnostics; the UI normally opens lazily below. In browser
/// mode this resolves through the lists endpoint — same board row (description,
/// members, auto-assign flag), just without task rows, which is all its only
/// caller (the Board settings overlay) reads.
pub async fn open_board(board_id: i64) -> Result<Board, String> {
    if !is_tauri() {
        return browser_get(&format!("/browser-api/boards/{board_id}/lists")).await;
    }
    invoke("open_board", one("boardId", serde_json::json!(board_id))).await
}

/// `board_lists(boardId)` → layout metadata only (lists + authoritative task
/// counts + tags, no tasks). The first fetch of a lazy board open.
pub async fn board_lists(board_id: i64) -> Result<Board, String> {
    if !is_tauri() {
        return browser_get(&format!("/browser-api/boards/{board_id}/lists")).await;
    }
    invoke("board_lists", one("boardId", serde_json::json!(board_id))).await
}

/// `list_page(listId, offset, limit)` → one dense-position page of a list's
/// tasks (fully detailed). The returned list carries the authoritative total.
pub async fn list_page(list_id: i64, offset: i64, limit: i64) -> Result<List, String> {
    if !is_tauri() {
        return browser_get(&format!(
            "/browser-api/lists/{list_id}/page?offset={offset}&limit={limit}"
        ))
        .await;
    }
    let mut args = Map::new();
    args.insert("listId".into(), serde_json::json!(list_id));
    args.insert("offset".into(), serde_json::json!(offset));
    args.insert("limit".into(), serde_json::json!(limit));
    invoke("list_page", args).await
}

/// `task_detail(taskId)` → a single card with all nested data attached.
pub async fn task_detail(task_id: i64) -> Result<Task, String> {
    if !is_tauri() {
        return browser_get(&format!("/browser-api/tasks/{task_id}")).await;
    }
    invoke("task_detail", one("taskId", serde_json::json!(task_id))).await
}

/// `task_for_comment(commentId)` → the card that owns a comment (Ctrl+G "Go to"
/// comment targets). Errors when the id is unknown.
pub async fn task_for_comment(comment_id: i64) -> Result<i64, String> {
    if !is_tauri() {
        return browser_get(&format!("/browser-api/comments/{comment_id}/task")).await;
    }
    invoke(
        "task_for_comment",
        one("commentId", serde_json::json!(comment_id)),
    )
    .await
}

/// One file from a Markdown export: its suggested filename plus rendered text.
#[derive(serde::Deserialize)]
pub struct ExportFile {
    pub filename: String,
    pub markdown: String,
}

/// `export_markdown(boardId, scope, format, listId?, taskId?, filter)` → the
/// files for the requested scope + format. The native side loads the *full*
/// board graph from SQLite (never the lazy-loaded UI state) and applies the same
/// [`CardFilter`] as the GUI, so exports match what the filters show. `format`
/// is `"single"` (one combined file) or `"lists"` (one per visible list).
pub async fn export_markdown(
    board_id: i64,
    scope: &str,
    format: &str,
    list_id: Option<i64>,
    task_id: Option<i64>,
    filter: &CardFilter,
) -> Result<Vec<ExportFile>, String> {
    if !is_tauri() {
        let mut body = serde_json::json!({ "scope": scope, "format": format });
        if let Some(id) = list_id {
            body["list_id"] = serde_json::json!(id);
        }
        if let Some(id) = task_id {
            body["task_id"] = serde_json::json!(id);
        }
        body["filter"] = serde_json::to_value(filter).map_err(|e| e.to_string())?;
        #[derive(serde::Deserialize)]
        struct ExportResponse {
            files: Vec<ExportFile>,
        }
        return browser_post::<ExportResponse>(
            &format!("/browser-api/boards/{board_id}/export-markdown"),
            body,
        )
        .await
        .map(|res| res.files);
    }
    let mut args = Map::new();
    args.insert("boardId".into(), serde_json::json!(board_id));
    args.insert("scope".into(), Value::String(scope.to_string()));
    args.insert("format".into(), Value::String(format.to_string()));
    if let Some(id) = list_id {
        args.insert("listId".into(), serde_json::json!(id));
    }
    if let Some(id) = task_id {
        args.insert("taskId".into(), serde_json::json!(id));
    }
    args.insert(
        "filter".into(),
        serde_json::to_value(filter).map_err(|e| e.to_string())?,
    );
    invoke::<Vec<ExportFile>>("export_markdown", args).await
}

/// Task 6: exports *every board* of one registered workspace as Markdown
/// (scope `"workspace"`, compact single-file-per-board format). Desktop only —
/// the browser mode has no per-workspace export endpoint, so it returns a clear
/// error instead. `board_id`/`list_id`/`task_id` are ignored by this scope.
pub async fn export_workspace_markdown(workspace_path: &str) -> Result<Vec<ExportFile>, String> {
    if !is_tauri() {
        return Err("workspace Markdown export is available in the desktop app only".to_string());
    }
    let mut args = Map::new();
    args.insert("boardId".into(), serde_json::json!(0)); // ignored for workspace scope
    args.insert("scope".into(), Value::String("workspace".to_string()));
    args.insert("format".into(), Value::String("single".to_string()));
    let filter = crate::board::CardFilter::default();
    args.insert(
        "filter".into(),
        serde_json::to_value(&filter).map_err(|e| e.to_string())?,
    );
    args.insert(
        "workspace".into(),
        Value::String(workspace_path.to_string()),
    );
    invoke::<Vec<ExportFile>>("export_markdown", args).await
}

pub async fn create_board(name: String, description: Option<String>) -> Result<i64, String> {
    if !is_tauri() {
        return browser_post(
            "/browser-api/boards",
            serde_json::json!({ "name": name, "description": description }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("name".into(), Value::String(name));
    if let Some(d) = description {
        args.insert("description".into(), Value::String(d));
    }
    invoke("create_board", args).await
}

/// `rename_board(boardId, name)`; browser mode goes through /browser-api (card 186).
pub async fn rename_board(board_id: i64, name: String) -> Result<(), String> {
    if !is_tauri() {
        return browser_post::<()>(
            &format!("/browser-api/boards/{board_id}/rename"),
            serde_json::json!({ "name": name }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("boardId".into(), serde_json::json!(board_id));
    args.insert("name".into(), Value::String(name));
    invoke::<()>("rename_board", args).await
}

pub async fn remove_board(board_id: i64) -> Result<(), String> {
    invoke::<()>("remove_board", one("boardId", serde_json::json!(board_id))).await
}

/// `add_list(boardId, name)` → new list id.
pub async fn add_list(board_id: i64, name: String) -> Result<i64, String> {
    if !is_tauri() {
        return browser_post(
            "/browser-api/lists",
            serde_json::json!({ "board_id": board_id, "name": name }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("boardId".into(), serde_json::json!(board_id));
    args.insert("name".into(), Value::String(name));
    invoke("add_list", args).await
}

/// `rename_list(listId, name)`; browser mode goes through /browser-api (card 185).
pub async fn rename_list(list_id: i64, name: String) -> Result<(), String> {
    if !is_tauri() {
        return browser_post::<()>(
            &format!("/browser-api/lists/{list_id}/rename"),
            serde_json::json!({ "name": name }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("listId".into(), serde_json::json!(list_id));
    args.insert("name".into(), Value::String(name));
    invoke::<()>("rename_list", args).await
}

/// `remove_list(listId)` → list (and its cards, via FK cascade) removed; browser mode goes through /browser-api (card 186).
pub async fn remove_list(list_id: i64) -> Result<(), String> {
    if !is_tauri() {
        return browser_delete::<()>(&format!("/browser-api/lists/{list_id}")).await;
    }
    invoke::<()>("remove_list", one("listId", serde_json::json!(list_id))).await
}

// Typed desktop/local-preview operations. Browser transport and Tauri host
// detection live in `backend`; the hosted service requires a distinct
// revision-aware adapter.

/// `set_list_hidden(listId, hidden)` → toggles the list's board visibility; browser mode goes through /browser-api (card 186).
pub async fn set_list_hidden(list_id: i64, hidden: bool) -> Result<(), String> {
    if !is_tauri() {
        return browser_post::<()>(
            &format!("/browser-api/lists/{list_id}/hidden"),
            serde_json::json!({ "hidden": hidden }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("listId".into(), serde_json::json!(list_id));
    args.insert("hidden".into(), serde_json::json!(hidden));
    invoke::<()>("set_list_hidden", args).await
}

/// `set_list_color(listId, hasColor, color)` → the list's custom top border color (card 149); browser mode goes through /browser-api.
pub async fn set_list_color(
    list_id: i64,
    has_color: bool,
    color: Option<String>,
) -> Result<(), String> {
    if !is_tauri() {
        return browser_post::<()>(
            &format!("/browser-api/lists/{list_id}/color"),
            serde_json::json!({ "has_color": has_color, "color": color }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("listId".into(), serde_json::json!(list_id));
    args.insert("hasColor".into(), serde_json::json!(has_color));
    args.insert("color".into(), serde_json::json!(color));
    invoke::<()>("set_list_color", args).await
}
/// `move_all_tasks(fromListId, toListId)` → moved count; browser mode goes through /browser-api (card 186).
pub async fn move_all_tasks(from_list_id: i64, to_list_id: i64) -> Result<usize, String> {
    if !is_tauri() {
        return browser_post::<usize>(
            &format!("/browser-api/lists/{from_list_id}/move-all-tasks"),
            serde_json::json!({ "to_list_id": to_list_id }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("fromListId".into(), serde_json::json!(from_list_id));
    args.insert("toListId".into(), serde_json::json!(to_list_id));
    invoke("move_all_tasks", args).await
}

/// `add_task(listId, name)` → new task id.
pub async fn add_task(list_id: i64, name: String) -> Result<i64, String> {
    if !is_tauri() {
        return browser_post(
            "/browser-api/tasks",
            serde_json::json!({ "list_id": list_id, "name": name }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("listId".into(), serde_json::json!(list_id));
    args.insert("name".into(), Value::String(name));
    invoke("add_task", args).await
}

/// `save_task(task)` — persists scalar fields; nested join data is ignored by
/// the backend, but we send the whole struct (serde field names as-is). In browser
/// mode this hits the local dev server's PUT route so card edits work there too.
pub async fn save_task(task: &Task) -> Result<(), String> {
    let v = serde_json::to_value(task).map_err(|e| e.to_string())?;
    if !is_tauri() {
        return browser_put::<()>(&format!("/browser-api/tasks/{}", task.id), v).await;
    }
    invoke::<()>("save_task", one("task", v)).await
}

/// `set_card_date(taskId, field, value)` — partial start/due update used by the
/// calendar drag-reschedule; only the given field changes. Browser mode uses the
/// local dev service rather than attempting unavailable Tauri IPC.
pub async fn set_card_date(task_id: i64, field: &str, value: String) -> Result<(), String> {
    if !is_tauri() {
        return browser_post::<()>(
            &format!("/browser-api/tasks/{task_id}/date"),
            serde_json::json!({ "field": field, "value": value }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("taskId".into(), serde_json::json!(task_id));
    args.insert("field".into(), Value::String(field.to_string()));
    args.insert("value".into(), Value::String(value));
    invoke::<()>("set_card_date", args).await
}

/// `delete_task(taskId)` — soft-deletes the card. In browser mode this hits the
/// local dev server's DELETE route (the Tauri command is unavailable there).
pub async fn delete_task(task_id: i64) -> Result<(), String> {
    if !is_tauri() {
        return browser_delete(&format!("/browser-api/tasks/{task_id}")).await;
    }
    invoke::<()>("delete_task", one("taskId", serde_json::json!(task_id))).await
}
/// Duplicates a list right after the original (card 246); returns the new list id.
pub async fn copy_list(list_id: i64) -> Result<i64, String> {
    invoke("copy_list", one("listId", serde_json::json!(list_id))).await
}

/// Duplicates a board as "<name> (copy)" (card 246); returns the new board id.
pub async fn copy_board(board_id: i64) -> Result<i64, String> {
    invoke("copy_board", one("boardId", serde_json::json!(board_id))).await
}

pub async fn copy_task(task_id: i64) -> Result<i64, String> {
    invoke("copy_task", one("taskId", serde_json::json!(task_id))).await
}
pub async fn remove_all_checklists(task_id: i64) -> Result<usize, String> {
    invoke(
        "remove_all_checklists",
        one("taskId", serde_json::json!(task_id)),
    )
    .await
}
pub async fn remove_all_tags_from_card(task_id: i64) -> Result<usize, String> {
    invoke(
        "remove_all_tags_from_card",
        one("taskId", serde_json::json!(task_id)),
    )
    .await
}

pub async fn minimize_window() -> Result<(), String> {
    invoke("minimize_window", Map::new()).await
}
pub async fn start_window_drag() -> Result<(), String> {
    invoke("start_window_drag", Map::new()).await
}
pub async fn toggle_window_maximized() -> Result<bool, String> {
    invoke("toggle_window_maximized", Map::new()).await
}
pub async fn window_is_maximized() -> Result<bool, String> {
    invoke("window_is_maximized", Map::new()).await
}
pub async fn close_window() -> Result<(), String> {
    invoke("close_window", Map::new()).await
}

/// `save_export_file(filename, content)` → desktop only: writes an export into
/// the Downloads folder (sanitised name, never overwriting) and returns its path.
pub async fn save_export_file(filename: &str, content: &str) -> Result<String, String> {
    let mut args = Map::new();
    args.insert("filename".into(), Value::String(filename.to_string()));
    args.insert("content".into(), Value::String(content.to_string()));
    invoke("save_export_file", args).await
}

/// `reveal_export_file(path)` → selects a saved export in Explorer/Finder.
pub async fn reveal_export_file(path: String) -> Result<(), String> {
    invoke("reveal_export_file", one("path", Value::String(path))).await
}

/// `open_external_url(url)` → opens a validated http(s) link in the system browser.
pub async fn open_external(url: String) -> Result<(), String> {
    invoke("open_external_url", one("url", Value::String(url))).await
}

// ---------------------------------------------------------------------------
// Local automation API (settings overlay)
// ---------------------------------------------------------------------------

/// Snapshot of the local taskitty-api server as reported by `api_status`.
#[derive(Clone, serde::Deserialize)]
pub struct ApiStatus {
    pub running: bool,
    pub url: String,
    pub pid: Option<u32>,
}

pub async fn api_status() -> Result<ApiStatus, String> {
    invoke("api_status", Map::new()).await
}
pub async fn api_start() -> Result<ApiStatus, String> {
    invoke("api_start", Map::new()).await
}
pub async fn api_stop() -> Result<ApiStatus, String> {
    invoke("api_stop", Map::new()).await
}

/// The persisted bearer token (generated on first use) shown in settings.
pub async fn api_token() -> Result<String, String> {
    invoke("api_token", Map::new()).await
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct WorkerConfig {
    pub project_dir: String,
    pub workspace: String,
    pub provider: String,
    pub model: String,
    pub schedule_enabled: bool,
    pub interval_minutes: u64,
    pub auto_approve: bool,
    pub last_scheduled_at: u64,
}
#[derive(Clone, Default, serde::Deserialize)]
pub struct WorkerStatus {
    pub running: bool,
    pub active_task_id: Option<i64>,
    pub last_started_at: Option<u64>,
    pub last_finished_at: Option<u64>,
    pub last_exit_code: Option<i32>,
    pub last_error: Option<String>,
}
#[derive(Clone, serde::Deserialize)]
pub struct WorkerSnapshot { pub config: WorkerConfig, pub status: WorkerStatus }
pub async fn automation_worker_get() -> Result<WorkerSnapshot, String> { invoke("automation_worker_get", Map::new()).await }
pub async fn automation_worker_save(config: WorkerConfig) -> Result<WorkerSnapshot, String> {
    invoke("automation_worker_save", one("config", serde_json::to_value(config).map_err(|e| e.to_string())?)).await
}
pub async fn automation_worker_run(task_id: Option<i64>, workspace: String, prompt: Option<String>) -> Result<WorkerStatus, String> {
    let mut args = one("taskId", serde_json::json!(task_id));
    args.insert("workspace".into(), Value::String(workspace));
    args.insert("prompt".into(), serde_json::json!(prompt));
    let result: Value = invoke("automation_worker_run", args).await?;
    serde_json::from_value(result.get("status").cloned().unwrap_or(Value::Null)).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Android companion endpoint: pairing + offline sync (task 194)
//
// Device tokens are deliberately never returned here — they appear only once,
// on the phone's pairing page. The desktop UI manages the opt-in LAN listener,
// the one-time pairing code and the paired-device registry.
// ---------------------------------------------------------------------------

/// A paired companion device as reported by the companion commands (no token).
#[derive(Clone, serde::Deserialize)]
pub struct CompanionDeviceView {
    pub id: String,
    pub name: String,
    pub created_at: String,
    #[serde(default)]
    pub last_seen_at: Option<String>,
}

/// Snapshot of the opt-in Android companion endpoint (task 194).
#[derive(Clone, serde::Deserialize)]
pub struct CompanionStatus {
    pub enabled: bool,
    /// Active transport: `"lan"` (plain HTTP) or `"tls"` (self-signed certificate).
    #[serde(default)]
    pub mode: String,
    pub bind_address: String,
    pub port: u16,
    /// LAN URL phones connect to once the endpoint is enabled and the server runs.
    pub url: String,
    #[serde(default)]
    pub tls_fingerprint: Option<String>,
    /// One-time pairing code currently on offer (display form), if any.
    #[serde(default)]
    pub pairing_code: Option<String>,
    /// QR SVG encoding the pairing URL; present while a code is on offer.
    #[serde(default)]
    pub qr_svg: Option<String>,
    #[serde(default)]
    pub devices: Vec<CompanionDeviceView>,
}

pub async fn companion_status() -> Result<CompanionStatus, String> {
    invoke("companion_status", Map::new()).await
}
/// `mode` selects the transport: `"lan"` (plain HTTP) or `"tls"` (self-signed certificate).
pub async fn companion_set_enabled(enabled: bool, mode: &str) -> Result<CompanionStatus, String> {
    let mut args = one("enabled", serde_json::json!(enabled));
    args.insert("mode".to_string(), Value::String(mode.to_string()));
    invoke("companion_set_enabled", args).await
}
pub async fn companion_pairing_start() -> Result<CompanionStatus, String> {
    invoke("companion_pairing_start", Map::new()).await
}
pub async fn companion_pairing_cancel() -> Result<CompanionStatus, String> {
    invoke("companion_pairing_cancel", Map::new()).await
}
pub async fn companion_device_revoke(device_id: &str) -> Result<CompanionStatus, String> {
    invoke(
        "companion_device_revoke",
        one("deviceId", Value::String(device_id.to_string())),
    )
    .await
}

/// Copies text to the system clipboard via `navigator.clipboard` (the WebView2/
/// Chromium shell provides it without an extra permission prompt).
pub async fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let window = web_sys::window().ok_or_else(|| "no window available".to_string())?;
    let clipboard = window.navigator().clipboard();
    JsFuture::from(clipboard.write_text(text))
        .await
        .map_err(|e| format!("could not copy to clipboard ({e:?})"))?;
    Ok(())
}

pub async fn set_task_hidden(task_id: i64, hidden: bool) -> Result<(), String> {
    if !is_tauri() {
        return browser_post::<()>(
            &format!("/browser-api/tasks/{task_id}/hidden"),
            serde_json::json!({ "hidden": hidden }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("taskId".into(), serde_json::json!(task_id));
    args.insert("hidden".into(), serde_json::json!(hidden));
    invoke::<()>("set_task_hidden", args).await
}

/// `toggle_done(taskId)` → new done state.
pub async fn toggle_done(task_id: i64) -> Result<bool, String> {
    invoke("toggle_done", one("taskId", serde_json::json!(task_id))).await
}

/// `move_task(taskId, toListId, position?)` — `position = null` appends at end.
pub async fn move_task(task_id: i64, to_list_id: i64, position: Option<i64>) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("taskId".into(), serde_json::json!(task_id));
    args.insert("toListId".into(), serde_json::json!(to_list_id));
    args.insert(
        "position".into(),
        position.map_or(Value::Null, |p| serde_json::json!(p)),
    );
    invoke::<()>("move_task", args).await
}

/// `add_checklist(cardId, name)` → new checklist id.
pub async fn add_checklist(card_id: i64, name: String) -> Result<i64, String> {
    let mut args = Map::new();
    args.insert("cardId".into(), serde_json::json!(card_id));
    args.insert("name".into(), Value::String(name));
    invoke("add_checklist", args).await
}

pub async fn remove_checklist(checklist_id: i64) -> Result<(), String> {
    invoke::<()>(
        "remove_checklist",
        one("checklistId", serde_json::json!(checklist_id)),
    )
    .await
}

/// `rename_checklist(checklistId, name)`.
pub async fn rename_checklist(checklist_id: i64, name: String) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("checklistId".into(), serde_json::json!(checklist_id));
    args.insert("name".into(), Value::String(name));
    invoke::<()>("rename_checklist", args).await
}

/// `add_todo(checklistId, name)` → new todo id.
pub async fn add_todo(checklist_id: i64, name: String) -> Result<i64, String> {
    let mut args = Map::new();
    args.insert("checklistId".into(), serde_json::json!(checklist_id));
    args.insert("name".into(), Value::String(name));
    invoke("add_todo", args).await
}

/// `rename_todo(todoId, name)`.
pub async fn rename_todo(todo_id: i64, name: String) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("todoId".into(), serde_json::json!(todo_id));
    args.insert("name".into(), Value::String(name));
    invoke::<()>("rename_todo", args).await
}

/// `toggle_todo(todoId)` → new done state.
pub async fn toggle_todo(todo_id: i64) -> Result<bool, String> {
    invoke("toggle_todo", one("todoId", serde_json::json!(todo_id))).await
}

pub async fn remove_todo(todo_id: i64) -> Result<(), String> {
    invoke::<()>("remove_todo", one("todoId", serde_json::json!(todo_id))).await
}

/// `add_comment(cardId, message)` → new comment id.
pub async fn add_comment(card_id: i64, message: String) -> Result<i64, String> {
    let mut args = Map::new();
    args.insert("cardId".into(), serde_json::json!(card_id));
    args.insert("message".into(), Value::String(message));
    invoke("add_comment", args).await
}

pub async fn delete_comment(comment_id: i64) -> Result<(), String> {
    invoke::<()>(
        "delete_comment",
        one("commentId", serde_json::json!(comment_id)),
    )
    .await
}

pub async fn edit_comment(comment_id: i64, message: String) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("commentId".into(), serde_json::json!(comment_id));
    args.insert("message".into(), Value::String(message));
    invoke::<()>("edit_comment", args).await
}

pub async fn open_comments_window(card_id: i64, board_id: i64) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("cardId".into(), serde_json::json!(card_id));
    args.insert("boardId".into(), serde_json::json!(board_id));
    invoke::<()>("open_comments_window", args).await
}

/// `create_tag(boardId, name, color?)` → new tag id.
pub async fn create_tag(board_id: i64, name: String, color: Option<String>) -> Result<i64, String> {
    let mut args = Map::new();
    args.insert("boardId".into(), serde_json::json!(board_id));
    args.insert("name".into(), Value::String(name));
    if let Some(color) = color {
        args.insert("color".into(), Value::String(color));
    }
    invoke("create_tag", args).await
}

pub async fn remove_tag(tag_id: i64) -> Result<(), String> {
    invoke::<()>("remove_tag", one("tagId", serde_json::json!(tag_id))).await
}

/// `add_tag_to_card(cardId, tagId)`.
pub async fn add_tag_to_card(card_id: i64, tag_id: i64) -> Result<(), String> {
    if !is_tauri() {
        return browser_post::<()>(
            &format!("/browser-api/tasks/{card_id}/tags"),
            serde_json::json!({ "tag_id": tag_id }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("cardId".into(), serde_json::json!(card_id));
    args.insert("tagId".into(), serde_json::json!(tag_id));
    invoke::<()>("add_tag_to_card", args).await
}

/// `remove_tag_from_card(cardId, tagId)`.
pub async fn remove_tag_from_card(card_id: i64, tag_id: i64) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("cardId".into(), serde_json::json!(card_id));
    args.insert("tagId".into(), serde_json::json!(tag_id));
    invoke::<()>("remove_tag_from_card", args).await
}

pub async fn list_members() -> Result<Vec<Member>, String> {
    if !is_tauri() {
        return browser_get("/browser-api/members").await;
    }
    invoke("list_members", Map::new()).await
}

/// `create_member(name, description?)` → new member id.
pub async fn create_member(name: String) -> Result<i64, String> {
    invoke("create_member", one("name", Value::String(name))).await
}

pub async fn save_member(
    id: i64,
    name: String,
    description: Option<String>,
) -> Result<usize, String> {
    let mut args = Map::new();
    args.insert("id".into(), serde_json::json!(id));
    args.insert("name".into(), Value::String(name));
    args.insert(
        "description".into(),
        description.map_or(Value::Null, Value::String),
    );
    invoke("save_member", args).await
}

pub async fn remove_member(id: i64) -> Result<usize, String> {
    invoke("remove_member", one("id", serde_json::json!(id))).await
}

pub async fn save_member_avatar(id: i64, avatar: Option<Vec<u8>>) -> Result<usize, String> {
    let mut args = Map::new();
    args.insert("id".into(), serde_json::json!(id));
    args.insert(
        "avatar".into(),
        avatar.map_or(Value::Null, |bytes| serde_json::json!(bytes)),
    );
    invoke("save_member_avatar", args).await
}

// --- Card ↔ member links -------------------------------------------------------

pub async fn add_member_to_card(card_id: i64, member_id: i64) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("cardId".into(), serde_json::json!(card_id));
    args.insert("memberId".into(), serde_json::json!(member_id));
    invoke::<()>("add_member_to_card", args).await
}

pub async fn remove_member_from_card(card_id: i64, member_id: i64) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("cardId".into(), serde_json::json!(card_id));
    args.insert("memberId".into(), serde_json::json!(member_id));
    invoke::<()>("remove_member_from_card", args).await
}

// --- Board ↔ member links -------------------------------------------------------

pub async fn add_member_to_board(board_id: i64, member_id: i64) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("boardId".into(), serde_json::json!(board_id));
    args.insert("memberId".into(), serde_json::json!(member_id));
    invoke::<()>("add_member_to_board", args).await
}

pub async fn remove_member_from_board(board_id: i64, member_id: i64) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("boardId".into(), serde_json::json!(board_id));
    args.insert("memberId".into(), serde_json::json!(member_id));
    invoke::<()>("remove_member_from_board", args).await
}

// --- Profile ("my member") ------------------------------------------------------

/// `get_my_member()` → the member marked as "me" in the active workspace (None when unset).
pub async fn get_my_member() -> Result<Option<Member>, String> {
    invoke("get_my_member", Map::new()).await
}

/// `set_my_member(memberId?)` → remembers which member is "me"; None clears it.
pub async fn set_my_member(member_id: Option<i64>) -> Result<(), String> {
    let args = match member_id {
        Some(id) => Map::from_iter([("memberId".into(), serde_json::json!(id))]),
        None => Map::new(),
    };
    invoke::<()>("set_my_member", args).await
}

/// `get_member_mentions(memberId)` → every @mention of that member (card titles,
/// descriptions, checklist names/items and comments), newest first.
pub async fn get_member_mentions(member_id: i64) -> Result<Vec<MentionEntry>, String> {
    invoke("get_member_mentions", one("memberId", serde_json::json!(member_id))).await
}

// --- Board description ----------------------------------------------------------

pub async fn save_board_description(board_id: i64, description: String) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("boardId".into(), serde_json::json!(board_id));
    args.insert("description".into(), Value::String(description));
    invoke::<()>("save_board_description", args).await
}

/// `save_board_auto_assign_tags(boardId, enabled)` — per-board toggle for auto-assigning
/// text-suggested tags when tasks are saved (card 121).
pub async fn save_board_auto_assign_tags(board_id: i64, enabled: bool) -> Result<(), String> {
    if !is_tauri() {
        return browser_post::<()>(
            &format!("/browser-api/boards/{board_id}/auto-assign-tags"),
            serde_json::json!({ "enabled": enabled }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("boardId".into(), serde_json::json!(board_id));
    args.insert("enabled".into(), Value::Bool(enabled));
    invoke::<()>("save_board_auto_assign_tags", args).await
}

/// `save_board_color_cards_by_first_tag(boardId, enabled)` — per-board toggle for coloring
/// cards by their first assigned tag (card 191).
pub async fn save_board_color_cards_by_first_tag(
    board_id: i64,
    enabled: bool,
) -> Result<(), String> {
    if !is_tauri() {
        return browser_post::<()>(
            &format!("/browser-api/boards/{board_id}/color-cards-by-first-tag"),
            serde_json::json!({ "enabled": enabled }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("boardId".into(), serde_json::json!(board_id));
    args.insert("enabled".into(), Value::Bool(enabled));
    invoke::<()>("save_board_color_cards_by_first_tag", args).await
}

// --- List ordering (list drag & drop) --------------------------------------------

/// `move_list(listId, beforeListId?)` — insert before that list / end when None.
pub async fn move_list(list_id: i64, before_list_id: Option<i64>) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("listId".into(), serde_json::json!(list_id));
    args.insert(
        "beforeListId".into(),
        before_list_id.map_or(Value::Null, |v| serde_json::json!(v)),
    );
    invoke::<()>("move_list", args).await
}

// --- Milestones (Unity: UR_TkMilestonesPanel) ------------------------------------

/// `list_milestones()` → categories with nested milestones + task counts.
pub async fn list_milestones() -> Result<Vec<MilestoneCategory>, String> {
    invoke("list_milestones", Map::new()).await
}

/// `add_milestone_category(name)` → new category id (Unity default: "New Milestone Category").
pub async fn add_milestone_category(name: String) -> Result<i64, String> {
    invoke("add_milestone_category", one("name", Value::String(name))).await
}

pub async fn rename_milestone_category(
    category_id: i64,
    name: String,
    color: Option<String>,
) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("categoryId".into(), serde_json::json!(category_id));
    args.insert("name".into(), Value::String(name));
    args.insert("color".into(), color.map_or(Value::Null, Value::String));
    invoke::<()>("rename_milestone_category", args).await
}

pub async fn remove_milestone_category(category_id: i64) -> Result<(), String> {
    invoke::<()>(
        "remove_milestone_category",
        one("categoryId", serde_json::json!(category_id)),
    )
    .await
}

/// `add_milestone(categoryId, name)` → new milestone id (Unity default: "New Milestone").
pub async fn add_milestone(category_id: i64, name: String) -> Result<i64, String> {
    let mut args = Map::new();
    args.insert("categoryId".into(), serde_json::json!(category_id));
    args.insert("name".into(), Value::String(name));
    invoke("add_milestone", args).await
}

/// `save_milestone(m)` — nested object uses the model's snake_case field names.
pub async fn save_milestone(m: &Milestone) -> Result<(), String> {
    let value = serde_json::to_value(m).map_err(|e| e.to_string())?;
    invoke::<()>("save_milestone", one("milestone", value)).await
}

/// `toggle_milestone_done(id)` → new done state.
pub async fn toggle_milestone_done(milestone_id: i64) -> Result<bool, String> {
    invoke(
        "toggle_milestone_done",
        one("milestoneId", serde_json::json!(milestone_id)),
    )
    .await
}

pub async fn remove_milestone(milestone_id: i64) -> Result<(), String> {
    invoke::<()>(
        "remove_milestone",
        one("milestoneId", serde_json::json!(milestone_id)),
    )
    .await
}

/// `import_milestones(categories)` → number of created milestones (default-template import).
pub async fn import_milestones(categories: Vec<TemplateCategory>) -> Result<usize, String> {
    let value = serde_json::to_value(&categories).map_err(|e| e.to_string())?;
    invoke("import_milestones", one("categories", value)).await
}

// --- Card ↔ milestone links --------------------------------------------------------

pub async fn link_card_to_milestone(card_id: i64, milestone_id: i64) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("cardId".into(), serde_json::json!(card_id));
    args.insert("milestoneId".into(), serde_json::json!(milestone_id));
    invoke::<()>("link_card_to_milestone", args).await
}

pub async fn unlink_card_from_milestone(card_id: i64, milestone_id: i64) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("cardId".into(), serde_json::json!(card_id));
    args.insert("milestoneId".into(), serde_json::json!(milestone_id));
    invoke::<()>("unlink_card_from_milestone", args).await
}

// --- Calendar & report data ----------------------------------------------------------

/// `calendar_tasks(from, to, boardIds, tagIds, memberIds)` → cards with any date
/// inside `[from, to)`, narrowed by the non-empty scope filters (AND-combined).
pub async fn calendar_tasks(
    from: String,
    to: String,
    board_ids: Vec<i64>,
    tag_ids: Vec<i64>,
    member_ids: Vec<i64>,
) -> Result<Vec<CalendarTask>, String> {
    if !is_tauri() {
        // Browser preview: the local server mirrors this command over HTTP. The ISO
        // bounds only contain `[0-9TZ:.]`, all legal in a query string, so no encoding.
        let ids = |values: &Vec<i64>| {
            values
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
                .join(",")
        };
        return browser_get(&format!(
            "/browser-api/calendar-tasks?from={from}&to={to}&boardIds={}&tagIds={}&memberIds={}",
            ids(&board_ids),
            ids(&tag_ids),
            ids(&member_ids)
        ))
        .await;
    }
    let mut args = Map::new();
    args.insert("from".into(), Value::String(from));
    args.insert("to".into(), Value::String(to));
    args.insert("boardIds".into(), serde_json::json!(board_ids));
    args.insert("tagIds".into(), serde_json::json!(tag_ids));
    args.insert("memberIds".into(), serde_json::json!(member_ids));
    invoke("calendar_tasks", args).await
}

/// `list_all_tags()` → every non-deleted tag across all boards (calendar scope filter options).
pub async fn list_all_tags() -> Result<Vec<Tag>, String> {
    if !is_tauri() {
        return browser_get("/browser-api/tags").await;
    }
    invoke("list_all_tags", Map::new()).await
}

/// `get_report_tasks()` → every card (with board/list names, tags and linked
/// milestones) for report generation; browser preview goes through /browser-api.
pub async fn get_report_tasks() -> Result<Vec<ReportTask>, String> {
    if !is_tauri() {
        return browser_get("/browser-api/report-tasks").await;
    }
    invoke("get_report_tasks", Map::new()).await
}

/// Persists a board tag's display and estimated-completion settings.
pub async fn save_tag(tag: &Tag) -> Result<(), String> {
    invoke(
        "save_tag",
        one("tag", serde_json::to_value(tag).map_err(|e| e.to_string())?),
    )
    .await
}

/// `get_outlook_tasks()` → compact workspace-wide data for Project Outlook.
pub async fn get_outlook_tasks() -> Result<Vec<OutlookTask>, String> {
    invoke("get_outlook_tasks", Map::new()).await
}

// --- Attachments ------------------------------------------------------------------

/// `card_attachments(taskId)` → the card's attachments with full file bytes.
/// Attachments are managed by the desktop shell; browser preview has no Tauri
/// IPC, so return an empty list there instead of erroring on every modal open.
pub async fn card_attachments(task_id: i64) -> Result<Vec<Attachment>, String> {
    if !is_tauri() {
        return Ok(Vec::new());
    }
    invoke(
        "card_attachments",
        one("taskId", serde_json::json!(task_id)),
    )
    .await
}

/// `task_comment_attachments(taskId)` → `(comment_id, attachment)` pairs with full file
/// bytes for every comment on the card. Same browser rule as [`card_attachments`].
pub async fn task_comment_attachments(task_id: i64) -> Result<Vec<(i64, Attachment)>, String> {
    if !is_tauri() {
        return Ok(Vec::new());
    }
    invoke(
        "task_comment_attachments",
        one("taskId", serde_json::json!(task_id)),
    )
    .await
}

/// `add_comment_attachment(commentId, name, dataB64)` → new attachment id (accumulates).
pub async fn add_comment_attachment(
    comment_id: i64,
    name: String,
    data_b64: String,
) -> Result<i64, String> {
    let mut args = Map::new();
    args.insert("commentId".into(), serde_json::json!(comment_id));
    args.insert("name".into(), Value::String(name));
    args.insert("dataB64".into(), Value::String(data_b64));
    invoke("add_comment_attachment", args).await
}

// --- Media library (card 71) ------------------------------------------------------

/// `list_media()` → unlinked image attachments available as reusable blog covers.
/// The media library lives in the desktop SQLite database; browser preview has no
/// Tauri IPC, so return an empty list there instead of erroring on every open.
pub async fn list_media() -> Result<Vec<MediaItem>, String> {
    if !is_tauri() {
        return Ok(Vec::new());
    }
    invoke("list_media", Map::new()).await
}

/// `upload_media(name, dataB64)` → new media-library id. Desktop only: the bytes
/// are stored in the workspace database next to the boards.
pub async fn upload_media(name: String, data_b64: String) -> Result<i64, String> {
    if !is_tauri() {
        return Err("the media library is available in the desktop app".into());
    }
    let mut args = Map::new();
    args.insert("name".into(), Value::String(name));
    args.insert("dataB64".into(), Value::String(data_b64));
    invoke("upload_media", args).await
}

/// `media_preview(attachmentId)` → data URL for thumbnail previews and inline
/// publishing; `None` when the item is gone. Desktop only (see [`list_media`]).
pub async fn media_preview(attachment_id: i64) -> Result<Option<String>, String> {
    if !is_tauri() {
        return Ok(None);
    }
    invoke(
        "media_preview",
        one("attachmentId", serde_json::json!(attachment_id)),
    )
    .await
}

/// `remove_media(attachmentId)` → deletes a media-library item. Desktop only.
pub async fn remove_media(attachment_id: i64) -> Result<(), String> {
    if !is_tauri() {
        return Err("the media library is available in the desktop app".into());
    }
    invoke::<()>(
        "remove_media",
        one("attachmentId", serde_json::json!(attachment_id)),
    )
    .await
}

/// Moves a list, including all of its cards, to the end of another board.
pub async fn move_list_to_board(list_id: i64, board_id: i64) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("listId".into(), serde_json::json!(list_id));
    args.insert("boardId".into(), serde_json::json!(board_id));
    invoke::<()>("move_list_to_board", args).await
}

/// Sends a recorded audio payload through the native ComfyUI proxy. Keeping the
/// request native avoids exposing cross-origin ComfyUI access to the WebView.
pub async fn transcribe_audio(comfy_url: String, data_b64: String) -> Result<String, String> {
    let mut args = Map::new();
    args.insert("comfyUrl".into(), Value::String(comfy_url));
    args.insert("dataB64".into(), Value::String(data_b64));
    invoke("transcribe_audio", args).await
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeVoiceStatus {
    pub models_dir: String,
    pub whisper_ready: bool,
    pub kokoro_ready: bool,
    pub ready: bool,
}

pub async fn native_voice_status() -> Result<NativeVoiceStatus, String> {
    invoke("native_voice_status", Map::new()).await
}

pub async fn install_native_voice_models() -> Result<NativeVoiceStatus, String> {
    invoke("install_native_voice_models", Map::new()).await
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeTranscriptionStatus {
    pub phase: String,
    pub progress: Option<i32>,
}

pub async fn native_transcription_status(
    operation_id: String,
) -> Result<Option<NativeTranscriptionStatus>, String> {
    invoke(
        "native_transcription_status",
        one("operationId", Value::String(operation_id)),
    )
    .await
}

pub async fn cancel_native_transcription(operation_id: String) -> Result<bool, String> {
    invoke(
        "cancel_native_transcription",
        one("operationId", Value::String(operation_id)),
    )
    .await
}

pub async fn transcribe_audio_native(
    data_b64: String,
    operation_id: String,
) -> Result<String, String> {
    let mut args = Map::new();
    args.insert("dataB64".into(), Value::String(data_b64));
    args.insert("operationId".into(), Value::String(operation_id));
    invoke("transcribe_audio_native", args).await
}

pub async fn synthesize_speech_native(text: String) -> Result<String, String> {
    invoke("synthesize_speech_native", one("text", Value::String(text))).await
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceLlmSettings {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceCommandInterpretation {
    pub title: String,
    pub provider: String,
}

pub async fn voice_llm_settings() -> Result<VoiceLlmSettings, String> {
    invoke("voice_llm_settings", Map::new()).await
}

pub async fn save_voice_llm_settings(
    provider: String,
    base_url: String,
    model: String,
    api_key: Option<String>,
) -> Result<VoiceLlmSettings, String> {
    let mut args = Map::new();
    args.insert("provider".into(), Value::String(provider));
    args.insert("baseUrl".into(), Value::String(base_url));
    args.insert("model".into(), Value::String(model));
    args.insert("apiKey".into(), api_key.map_or(Value::Null, Value::String));
    invoke("save_voice_llm_settings", args).await
}

pub async fn clear_voice_llm_api_key() -> Result<VoiceLlmSettings, String> {
    invoke("clear_voice_llm_api_key", Map::new()).await
}

pub async fn list_voice_llm_models() -> Result<Vec<String>, String> {
    invoke("list_voice_llm_models", Map::new()).await
}

pub async fn test_voice_llm_provider() -> Result<String, String> {
    invoke("test_voice_llm_provider", Map::new()).await
}

pub async fn interpret_voice_command(text: String) -> Result<VoiceCommandInterpretation, String> {
    invoke("interpret_voice_command", one("text", Value::String(text))).await
}

pub async fn scan_comfyui_instances(subnet_prefix: String) -> Result<Vec<String>, String> {
    invoke(
        "scan_comfyui_instances",
        one("subnetPrefix", Value::String(subnet_prefix)),
    )
    .await
}

/// move_board(boardId, beforeBoardId?) - insert before that board / end when None (sidebar reorder).
pub async fn move_board(board_id: i64, before_board_id: Option<i64>) -> Result<(), String> {
    if !is_tauri() {
        return browser_post::<()>(
            &format!("/browser-api/boards/{board_id}/move"),
            serde_json::json!({ "before_board_id": before_board_id }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("boardId".into(), serde_json::json!(board_id));
    args.insert(
        "beforeBoardId".into(),
        before_board_id.map_or(Value::Null, |v| serde_json::json!(v)),
    );
    invoke::<()>("move_board", args).await
}

pub async fn card_cover(task_id: i64) -> Result<Option<Attachment>, String> {
    if !is_tauri() {
        return browser_get(&format!("/browser-api/tasks/{task_id}/cover")).await;
    }
    invoke("card_cover", one("taskId", serde_json::json!(task_id))).await
}

/// `add_attachment(cardId, name, dataB64)` → new attachment id. Uploads accumulate;
/// image uploads become the card's cover by default (card 213).
pub async fn add_attachment(card_id: i64, name: String, data_b64: String) -> Result<i64, String> {
    let mut args = Map::new();
    args.insert("cardId".into(), serde_json::json!(card_id));
    args.insert("name".into(), Value::String(name));
    args.insert("dataB64".into(), Value::String(data_b64));
    invoke("add_attachment", args).await
}

pub async fn remove_attachment(attachment_id: i64) -> Result<(), String> {
    invoke::<()>(
        "remove_attachment",
        one("attachmentId", serde_json::json!(attachment_id)),
    )
    .await
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentMigrationResult {
    pub migrated: usize,
    pub backup_path: String,
}

/// Explicit desktop-only migration. The backend creates a SQLite backup before
/// changing any attachment rows; browser preview deliberately has no fallback.
pub async fn migrate_attachments_to_filesystem() -> Result<AttachmentMigrationResult, String> {
    if !is_tauri() {
        return Err("attachment filesystem migration is available only in the desktop app".into());
    }
    invoke("migrate_attachments_to_filesystem", Map::new()).await
}

pub async fn save_attachment_metadata(attachment: &Attachment) -> Result<(), String> {
    let value = serde_json::to_value(attachment).map_err(|e| e.to_string())?;
    invoke("save_attachment_metadata", one("attachment", value)).await
}
pub async fn set_card_cover(task_id: i64, attachment_id: Option<i64>) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("taskId".into(), serde_json::json!(task_id));
    args.insert(
        "attachmentId".into(),
        attachment_id.map_or(Value::Null, |id| serde_json::json!(id)),
    );
    invoke::<()>("set_card_cover", args).await
}

// --- Workflow flags -----------------------------------------------------------------

/// `toggle_doing(taskId)` → new doing state (board auto-move rules apply).
pub async fn toggle_doing(task_id: i64) -> Result<bool, String> {
    invoke("toggle_doing", one("taskId", serde_json::json!(task_id))).await
}

/// `toggle_onHold(taskId)` → new on-hold state (board auto-move rules apply).
pub async fn toggle_on_hold(task_id: i64) -> Result<bool, String> {
    invoke("toggle_on_hold", one("taskId", serde_json::json!(task_id))).await
}

pub async fn save_board_workflow_rules(
    board_id: i64,
    move_done: bool,
    done_list_id: i64,
    move_doing: bool,
    doing_list_id: i64,
    move_on_hold: bool,
    on_hold_list_id: i64,
) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("boardId".into(), serde_json::json!(board_id));
    args.insert("moveDone".into(), serde_json::json!(move_done));
    args.insert("doneListId".into(), serde_json::json!(done_list_id));
    args.insert("moveDoing".into(), serde_json::json!(move_doing));
    args.insert("doingListId".into(), serde_json::json!(doing_list_id));
    args.insert("moveOnHold".into(), serde_json::json!(move_on_hold));
    args.insert("onHoldListId".into(), serde_json::json!(on_hold_list_id));
    invoke::<()>("save_board_workflow_rules", args).await
}

/// `list_notes()` → workspace notes; browser mode goes through /browser-api.
pub async fn list_notes() -> Result<Vec<Note>, String> {
    if !is_tauri() {
        return browser_get("/browser-api/notes").await;
    }
    invoke("list_notes", Map::new()).await
}
/// `create_note(title, content)` → new note id; browser mode goes through /browser-api.
pub async fn create_note(title: String, content: Option<String>) -> Result<i64, String> {
    if !is_tauri() {
        return browser_post::<i64>(
            "/browser-api/notes",
            serde_json::json!({ "title": title, "content": content }),
        )
        .await;
    }
    let mut args = one("title", Value::String(title));
    args.insert("content".into(), content.map_or(Value::Null, Value::String));
    invoke("create_note", args).await
}
/// `save_note(noteId, title, content)` → updates a note; browser mode goes through /browser-api.
pub async fn save_note(note_id: i64, title: String, content: Option<String>) -> Result<(), String> {
    if !is_tauri() {
        return browser_put::<()>(
            &format!("/browser-api/notes/{note_id}"),
            serde_json::json!({ "title": title, "content": content }),
        )
        .await;
    }
    let mut args = one("noteId", serde_json::json!(note_id));
    args.insert("title".into(), Value::String(title));
    args.insert("content".into(), content.map_or(Value::Null, Value::String));
    invoke("save_note", args).await
}
/// `remove_note(noteId)` → deletes a note; browser mode goes through /browser-api.
pub async fn remove_note(note_id: i64) -> Result<(), String> {
    if !is_tauri() {
        return browser_delete::<()>(&format!("/browser-api/notes/{note_id}")).await;
    }
    invoke("remove_note", one("noteId", serde_json::json!(note_id))).await
}

// --- Mind map thoughts ----------------------------------------------------------

/// Thoughts live in the workspace database (`mindmap_thought` table), so they
/// survive reloads and restarts — unlike the old in-memory signal.
pub async fn list_mindmap_thoughts() -> Result<Vec<MindMapThought>, String> {
    if !is_tauri() {
        return browser_get("/browser-api/mindmap").await;
    }
    invoke("list_mindmap_thoughts", Map::new()).await
}
pub async fn create_mindmap_thought(title: String, body: Option<String>, x: f64, y: f64) -> Result<i64, String> {
    if !is_tauri() {
        return browser_post::<i64>("/browser-api/mindmap", serde_json::json!({ "title": title, "body": body, "x": x, "y": y })).await;
    }
    let mut args = one("title", Value::String(title));
    args.insert("body".into(), body.map_or(Value::Null, Value::String));
    args.insert("x".into(), serde_json::json!(x)); args.insert("y".into(), serde_json::json!(y));
    invoke("create_mindmap_thought", args).await
}
pub async fn save_mindmap_thought(
    thought_id: i64,
    title: String,
    body: Option<String>,
    parent_id: Option<i64>, x: f64, y: f64,
) -> Result<(), String> {
    if !is_tauri() {
        return browser_put::<()>(
            &format!("/browser-api/mindmap/{thought_id}"),
            serde_json::json!({ "title": title, "body": body, "parent_id": parent_id, "x": x, "y": y }),
        )
        .await;
    }
    let mut args = one("thoughtId", serde_json::json!(thought_id));
    args.insert("title".into(), Value::String(title));
    args.insert("body".into(), body.map_or(Value::Null, Value::String));
    args.insert("parentId".into(), serde_json::json!(parent_id)); args.insert("x".into(), serde_json::json!(x)); args.insert("y".into(), serde_json::json!(y));
    invoke("save_mindmap_thought", args).await
}
pub async fn remove_mindmap_thought(thought_id: i64) -> Result<(), String> {
    if !is_tauri() {
        return browser_delete::<()>(&format!("/browser-api/mindmap/{thought_id}")).await;
    }
    invoke(
        "remove_mindmap_thought",
        one("thoughtId", serde_json::json!(thought_id)),
    )
    .await
}

// --- Flow chart -------------------------------------------------------------------

/// The flow chart document lives in the workspace database (`flow_chart` table),
/// so it travels with the workspace across machines and profiles (card 64).
pub async fn load_flow_chart() -> Result<Option<FlowChart>, String> {
    invoke("load_flow_chart", Map::new()).await
}
pub async fn save_flow_chart(title: String, document: Option<String>) -> Result<i64, String> {
    let mut args = one("title", Value::String(title));
    args.insert(
        "document".into(),
        document.map_or(Value::Null, Value::String),
    );
    invoke("save_flow_chart", args).await
}

/// One-shot task target supplied by a `taskitty://task/<id>` desktop launch.
pub async fn take_launch_task_id() -> Result<Option<i64>, String> {
    if !is_tauri() {
        return Ok(None);
    }
    invoke("take_launch_task_id", Map::new()).await
}

/// Version stored inside the currently open workspace database.
pub async fn workspace_version() -> Result<String, String> {
    invoke("workspace_version", Map::new()).await
}

/// Description saved inside the currently open workspace database.
pub async fn workspace_description() -> Result<String, String> {
    invoke("workspace_description", Map::new()).await
}

/// Save the workspace description; empty text clears it.
pub async fn save_workspace_description(description: String) -> Result<(), String> {
    invoke::<()>("save_workspace_description", one("description", Value::String(description))).await
}

/// Bump the current workspace version through one of the three release paths.
pub async fn bump_workspace_version(kind: String) -> Result<String, String> {
    invoke("bump_workspace_version", one("kind", Value::String(kind))).await
}

/// `toggle_released(taskId)` stamps `released_datetime` when turning on.
pub async fn toggle_released(task_id: i64) -> Result<bool, String> {
    invoke("toggle_released", one("taskId", serde_json::json!(task_id))).await
}

// --- Workspaces ---------------------------------------------------------------

/// One row of the workspace list (`list_workspaces`).
#[derive(Clone, Debug, serde::Deserialize)]
pub struct WorkspaceEntry {
    /// Display label: the file name without extension.
    pub name: String,
    /// Absolute path of the database file.
    pub path: String,
    /// Stable reference alias for `#tk:workspace:<alias>` refs (never changes on rename).
    #[serde(default)]
    pub alias: String,
    /// True for the workspace currently open in this app instance.
    pub active: bool,
    /// True for the built-in default (cannot be removed).
    pub default: bool,
    /// Group id when the workspace is assigned to a named group (None = ungrouped).
    #[serde(default)]
    pub group_id: Option<i64>,
    /// True when the workspace is pinned as a favorite (star; shown first in lists).
    #[serde(default)]
    pub favorite: bool,
    /// True when this is a managed cache of an online workspace, not an
    /// independent local workspace that can be published as a new one.
    #[serde(default)]
    pub online_cache: bool,
    #[serde(default)]
    pub project_dir: Option<String>,
}

/// One named group that categorizes workspaces (`list_workspace_groups`).
/// Groups are nestable: `parent_id = None` = top-level folder, otherwise the
/// id of the parent folder.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct WorkspaceGroup {
    pub id: i64,
    pub name: String,
    /// Stable reference alias for `#tk:workspacegroup:<alias>` refs (never changes on rename).
    #[serde(default)]
    pub alias: String,
    /// The id of the parent group (folder). `None` = top-level folder.
    #[serde(default)]
    pub parent_id: Option<i64>,
    /// Optional short display icon (emoji/symbol) for the group head; `None` renders the default mark.
    #[serde(default)]
    pub icon: Option<String>,
    /// Optional `#rrggbb` color for the group head mark; `None` uses the theme accent.
    #[serde(default)]
    pub color: Option<String>,
}

/// One entry of a folder listing (`list_dir`).
#[derive(Clone, Debug, serde::Deserialize)]
pub struct DirEntry {
    pub name: String,
    /// Absolute path of the entry (use as `dirPath` to navigate into it).
    pub path: String,
    pub is_dir: bool,
}

/// Result of `list_dir`: resolved folder, its parent and sorted entries.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct DirListing {
    pub current: String,
    pub parent: Option<String>,
    pub entries: Vec<DirEntry>,
}

/// Per-folder outcome of `create_workspaces_from_dir`.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct BatchOutcome {
    /// Subfolder name the workspace was derived from.
    pub name: String,
    /// `"created"`, `"skipped"` (already registered) or `"failed"`.
    pub status: String,
    /// Failure reason for `"failed"` items; empty otherwise.
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineServiceSettings {
    pub base_url: String,
    pub has_token: bool,
    #[serde(default)]
    pub remembered_email: Option<String>,
    #[serde(default)]
    pub remember_mode: String,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RememberedOnlineLogin {
    pub email: String,
    pub password: Option<String>,
    pub remember_mode: String,
}

#[derive(Clone, Debug, serde::Deserialize)]
pub struct OnlineWorkspace {
    pub id: String,
    pub name: String,
    pub revision: i64,
    pub role: String,
}

/// `list_workspaces()` → known databases; the default is first, `active` = open now.
pub async fn list_workspaces() -> Result<Vec<WorkspaceEntry>, String> {
    if !is_tauri() {
        return browser_get("/browser-api/workspaces").await;
    }
    invoke("list_workspaces", Map::new()).await
}

/// `scan_dir_for_dbs(dirPath)` → all `.sqlite` / `.taskitty` files under the folder.
pub async fn scan_dir_for_dbs(dir_path: String) -> Result<Vec<String>, String> {
    invoke("scan_dir_for_dbs", one("dirPath", Value::String(dir_path))).await
}

/// `list_dir(dirPath)` → one level of a folder (empty path = current directory).
pub async fn list_dir(dir_path: String) -> Result<DirListing, String> {
    invoke("list_dir", one("dirPath", Value::String(dir_path))).await
}

/// `add_workspace(path)` → register an existing database (validates the schema first).
pub async fn add_workspace(path: String) -> Result<WorkspaceEntry, String> {
    invoke("add_workspace", one("path", Value::String(path))).await
}

/// `create_workspace(name)` → new empty database in the data dir.
pub async fn create_workspace(name: String) -> Result<WorkspaceEntry, String> {
    invoke("create_workspace", one("name", Value::String(name))).await
}

/// `duplicate_workspace(path)` → independent local copy "<name> (copy)" (card 312).
pub async fn duplicate_workspace(path: String) -> Result<WorkspaceEntry, String> {
    invoke("duplicate_workspace", one("path", Value::String(path))).await
}

/// `switch_workspace(path)` → open that database as the active workspace.
pub async fn switch_workspace(path: String) -> Result<WorkspaceEntry, String> {
    invoke("switch_workspace", one("path", Value::String(path))).await
}

/// `forget_workspace(path)` → remove from the list (the file is kept on disk).
pub async fn forget_workspace(path: String) -> Result<(), String> {
    invoke::<()>("forget_workspace", one("path", Value::String(path))).await
}

/// `list_workspace_groups()` → named groups in registry order.
pub async fn online_service_settings() -> Result<OnlineServiceSettings, String> {
    invoke("online_service_settings", Map::new()).await
}

pub async fn blog_credential_status(endpoint: String) -> Result<BlogCredentialStatus, String> {
    invoke("blog_credential_status", one("endpoint", Value::String(endpoint))).await
}

/// The posts endpoint remembered from previous runs ("" when never saved).
/// Desktop-only: the browser build has no app data dir to read it from.
pub async fn blog_saved_endpoint() -> Result<String, String> {
    invoke("blog_saved_endpoint", Map::new()).await
}

/// Normalize and remember the posts endpoint so the next app start can look the
/// vault record up by the same key.
pub async fn blog_save_endpoint(endpoint: String) -> Result<String, String> {
    invoke("blog_save_endpoint", one("endpoint", Value::String(endpoint))).await
}

pub async fn load_blog_credentials(endpoint: String) -> Result<Option<LoadedBlogCredentials>, String> {
    invoke("load_blog_credentials", one("endpoint", Value::String(endpoint))).await
}

pub async fn save_blog_credentials(
    endpoint: String,
    username: String,
    application_password: String,
    remember_mode: String,
) -> Result<BlogCredentialStatus, String> {
    let mut args = Map::new();
    args.insert("endpoint".into(), Value::String(endpoint));
    args.insert("username".into(), Value::String(username));
    args.insert("applicationPassword".into(), Value::String(application_password));
    args.insert("rememberMode".into(), Value::String(remember_mode));
    invoke("save_blog_credentials", args).await
}

/// Publishes through the native sidecar. The remote blog host therefore sees a
/// normal desktop HTTP request instead of a Tauri-WebView request that may be
/// rejected by its browser CORS policy.
pub async fn publish_blog_post(
    endpoint: String,
    username: String,
    application_password: String,
    title: String,
    content: String,
    status: String,
    image: String,
    date: String,
) -> Result<BlogPublishResult, String> {
    let mut args = Map::new();
    args.insert("endpoint".into(), Value::String(endpoint));
    args.insert("username".into(), Value::String(username));
    args.insert("applicationPassword".into(), Value::String(application_password));
    args.insert("title".into(), Value::String(title));
    args.insert("content".into(), Value::String(content));
    args.insert("status".into(), Value::String(status));
    args.insert("image".into(), Value::String(image));
    args.insert("date".into(), Value::String(date));
    invoke("publish_blog_post", args).await
}

/// Lists posts through the native sidecar; the caller parses the response with
/// the same defensive display parser used by the browser preview.
pub async fn list_blog_posts(
    endpoint: String,
    username: String,
    application_password: String,
) -> Result<String, String> {
    let mut args = Map::new();
    args.insert("endpoint".into(), Value::String(endpoint));
    args.insert("username".into(), Value::String(username));
    args.insert("applicationPassword".into(), Value::String(application_password));
    invoke("list_blog_posts", args).await
}

pub async fn save_online_service_settings(
    base_url: String,
    token: Option<String>,
) -> Result<OnlineServiceSettings, String> {
    let mut args = Map::new();
    args.insert("baseUrl".into(), Value::String(base_url));
    if let Some(token) = token {
        args.insert("token".into(), Value::String(token));
    }
    invoke("save_online_service_settings", args).await
}

/// Signs in with the account email/password over HTTPS. The credential vault
/// stores the token and, if selected, the email or email and password.
pub async fn login_online_service(
    base_url: String,
    email: String,
    password: String,
    remember_mode: String,
) -> Result<OnlineServiceSettings, String> {
    let mut args = Map::new();
    args.insert("baseUrl".into(), Value::String(base_url));
    args.insert("email".into(), Value::String(email));
    args.insert("password".into(), Value::String(password));
    args.insert("rememberMode".into(), Value::String(remember_mode));
    invoke("login_online_service", args).await
}

pub async fn online_saved_login(base_url: String) -> Result<Option<RememberedOnlineLogin>, String> {
    invoke("online_saved_login", one("baseUrl", Value::String(base_url))).await
}

pub async fn logout_online_service() -> Result<OnlineServiceSettings, String> {
    invoke("logout_online_service", Map::new()).await
}

pub async fn list_online_workspaces() -> Result<Vec<OnlineWorkspace>, String> {
    invoke("list_online_workspaces", Map::new()).await
}

pub async fn create_online_workspace(
    name: String,
    source_workspace_path: String,
) -> Result<WorkspaceEntry, String> {
    let mut args = Map::new();
    args.insert("name".into(), Value::String(name));
    args.insert(
        "sourceWorkspacePath".into(),
        Value::String(source_workspace_path),
    );
    invoke("create_online_workspace", args).await
}

pub async fn open_online_workspace(workspace_id: String) -> Result<WorkspaceEntry, String> {
    invoke(
        "open_online_workspace",
        one("workspaceId", Value::String(workspace_id)),
    )
    .await
}

pub async fn delete_online_workspace(workspace_id: String) -> Result<(), String> {
    invoke(
        "delete_online_workspace",
        one("workspaceId", Value::String(workspace_id)),
    )
    .await
}

/// Makes a managed cache into an ordinary named local workspace. This is local
/// only: the backend does not contact a service or derive ownership from its
/// technical cache folder name.
pub async fn promote_online_cache_to_local(
    workspace_id: String,
    local_name: String,
    archive_existing: bool,
) -> Result<WorkspaceEntry, String> {
    let mut args = one("workspaceId", Value::String(workspace_id));
    args.insert("localName".into(), Value::String(local_name));
    args.insert("archiveExisting".into(), Value::Bool(archive_existing));
    invoke("promote_online_cache_to_local", args).await
}

pub async fn push_online_workspace(workspace_id: String) -> Result<OnlineWorkspace, String> {
    invoke(
        "push_online_workspace",
        one("workspaceId", Value::String(workspace_id)),
    )
    .await
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineWorkspaceFetch {
    pub workspace: OnlineWorkspace,
    pub local_revision: i64,
    pub remote_changed: bool,
}

/// Reads only the shared service revision; it does not download a snapshot.
pub async fn fetch_online_workspace(workspace_id: String) -> Result<OnlineWorkspaceFetch, String> {
    invoke(
        "fetch_online_workspace",
        one("workspaceId", Value::String(workspace_id)),
    )
    .await
}

/// Safely downloads a newer snapshot. The backend rejects it if local and
/// remote changes coexist, rather than silently replacing either copy.
pub async fn pull_online_workspace(workspace_id: String) -> Result<OnlineWorkspace, String> {
    invoke(
        "pull_online_workspace",
        one("workspaceId", Value::String(workspace_id)),
    )
    .await
}

/// Uploads the active workspace only when it is an online cache. `None` means
/// the active workspace is local, which is a deliberate no-op.
pub async fn sync_active_online_workspace() -> Result<Option<OnlineWorkspace>, String> {
    invoke("sync_active_online_workspace", Map::new()).await
}

pub async fn list_workspace_groups() -> Result<Vec<WorkspaceGroup>, String> {
    if !is_tauri() {
        return browser_get("/browser-api/workspace-groups").await;
    }
    invoke("list_workspace_groups", Map::new()).await
}

/// `create_workspace_group(name, parentId)` → new group (empty/duplicate names
/// are rejected). `parentId` null = top-level folder.
pub async fn create_workspace_group(
    name: String,
    parent_id: Option<i64>,
) -> Result<WorkspaceGroup, String> {
    if !is_tauri() {
        return browser_post(
            "/browser-api/workspace-groups",
            serde_json::json!({ "name": name, "parent_id": parent_id }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("name".into(), Value::String(name));
    if let Some(pid) = parent_id {
        args.insert("parentId".into(), Value::from(pid));
    }
    invoke("create_workspace_group", args).await
}

/// `move_workspace_group(id, parentId)` → move a group to a new parent folder
/// (null = top-level). The group's workspaces keep their assignment.
pub async fn move_workspace_group(
    id: i64,
    parent_id: Option<i64>,
) -> Result<WorkspaceGroup, String> {
    if !is_tauri() {
        return browser_post(
            &format!("/browser-api/workspace-groups/{id}/move"),
            serde_json::json!({ "parent_id": parent_id }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("id".into(), Value::from(id));
    if let Some(pid) = parent_id {
        args.insert("parentId".into(), Value::from(pid));
    }
    invoke("move_workspace_group", args).await
}

/// `rename_workspace_group(id, name)` → renamed group (members keep their assignment).
pub async fn rename_workspace_group(id: i64, name: String) -> Result<WorkspaceGroup, String> {
    if !is_tauri() {
        return browser_post(
            &format!("/browser-api/workspace-groups/{id}/rename"),
            serde_json::json!({ "name": name }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("id".into(), Value::from(id));
    args.insert("name".into(), Value::String(name));
    invoke("rename_workspace_group", args).await
}

/// `set_workspace_group_style(id, icon?, color?)` → restyled group. Each argument is
/// tri-state: `None` leaves that field untouched, an empty string clears it, anything
/// else sets it (icon = short text/emoji, color = `#rrggbb`).
pub async fn set_workspace_group_style(
    id: i64,
    icon: Option<String>,
    color: Option<String>,
) -> Result<WorkspaceGroup, String> {
    if !is_tauri() {
        return browser_post(
            &format!("/browser-api/workspace-groups/{id}/style"),
            serde_json::json!({ "icon": icon, "color": color }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("id".into(), Value::from(id));
    if let Some(icon) = icon {
        args.insert("icon".into(), Value::String(icon));
    }
    if let Some(color) = color {
        args.insert("color".into(), Value::String(color));
    }
    invoke("set_workspace_group_style", args).await
}

/// `delete_workspace_group(id)` → group removed; its workspaces become ungrouped.
pub async fn delete_workspace_group(id: i64) -> Result<(), String> {
    if !is_tauri() {
        return browser_delete(&format!("/browser-api/workspace-groups/{id}")).await;
    }
    invoke::<()>("delete_workspace_group", one("id", Value::from(id))).await
}

/// `assign_workspace_to_group(path, groupId)` → move a workspace into a group (null = ungrouped).
pub async fn assign_workspace_to_group(path: String, group_id: Option<i64>) -> Result<(), String> {
    if !is_tauri() {
        return browser_post(
            "/browser-api/workspace-groups/assign",
            serde_json::json!({ "path": path, "group_id": group_id }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("path".into(), Value::String(path));
    if let Some(gid) = group_id {
        args.insert("groupId".into(), Value::from(gid));
    }
    invoke::<()>("assign_workspace_to_group", args).await
}

/// `toggle_workspace_favorite(path)` → toggles the star/pin flag of a registered
/// workspace and returns its updated entry (favorites are pinned at the top).
pub async fn toggle_workspace_favorite(path: String) -> Result<WorkspaceEntry, String> {
    if !is_tauri() {
        return browser_post(
            "/browser-api/workspaces/favorite",
            serde_json::json!({ "path": path }),
        )
        .await;
    }
    invoke(
        "toggle_workspace_favorite",
        one("path", Value::String(path)),
    )
    .await
}

/// `create_workspaces_from_dir(dirPath, groupId?)` → one new workspace per immediate
/// subfolder of the directory (existing workspaces are skipped). Desktop only —
/// there is no browser-mode equivalent because it writes into the app data dir.
pub async fn create_workspaces_from_dir(
    dir_path: String,
    group_id: Option<i64>,
) -> Result<Vec<BatchOutcome>, String> {
    let mut args = Map::new();
    args.insert("dirPath".into(), Value::String(dir_path));
    if let Some(gid) = group_id {
        args.insert("groupId".into(), Value::from(gid));
    }
    invoke("create_workspaces_from_dir", args).await
}

/// Writes `taskitty.json` in a user-selected project folder for a registered workspace.
pub async fn write_project_config(
    dir_path: String,
    workspace_path: String,
    replace: bool,
    author_id: Option<i64>,
    author_name: Option<String>,
) -> Result<String, String> {
    let mut args = Map::new();
    args.insert("dirPath".into(), Value::String(dir_path));
    args.insert("workspacePath".into(), Value::String(workspace_path));
    args.insert("replace".into(), Value::Bool(replace));
    if let Some(author_id) = author_id {
        args.insert("authorId".into(), Value::from(author_id));
        if let Some(name) = author_name {
            args.insert("authorName".into(), Value::String(name));
        }
    }

    invoke("write_project_config", args).await
}
