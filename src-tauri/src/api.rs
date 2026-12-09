//! Local automation API shared by the desktop app and `taskitty-api` binary.
//!
//! This deliberately binds only to loopback by default. It accepts the app's
//! persisted active workspace by default; an explicit workspace must already be
//! known in `workspaces.json`, so the API cannot be used as a generic SQLite
//! opener. Task 194 adds an opt-in LAN companion endpoint (pairing + offline
//! sync) that only starts when the user enables it in settings; the loopback
//! default is unchanged.

use std::{path::PathBuf, sync::Arc};

use axum::{
    body::Body,
    extract::{Query, Path, Request, State},
    http::{header::{AUTHORIZATION, CONTENT_TYPE}, HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use sha2::{Digest, Sha256};
use getrandom::fill;
use serde::Deserialize;
use serde_json::{json, Value};
use taskitty_model::{Board, CardFilter, ExportFormat, ExportScope, List, MediaItem, Member, Milestone, MilestoneCategory, ReportKind, ReportFilter, Tag, Task};

use crate::{automation_worker, blog_credentials, db::AppDb, mutate, query, workspace, xworkspace};

/// Mind map and Flow chart routes (the two free-form canvases of a workspace).
mod canvas;

const DEFAULT_PORT: u16 = 38_473;

/// Shared state for the API routes: the desktop master token plus the opt-in
/// companion pairing stores (task 194). Both listeners — loopback and LAN —
/// share the same device registry, idempotency journal and revision log.
#[derive(Clone)]
struct ApiState {
    token: Arc<String>,
    /// Paired-device registry + one-time pairing code (file-backed).
    devices: Arc<CompanionStore>,
    /// `clientMutationId` → original response, so offline retries replay instead of duplicating work.
    mutations: Arc<MutationStore>,
    /// Per-workspace revision counter + change feed for conflict detection and pull sync.
    revisions: Arc<RevisionLog>,
    /// True on the LAN companion listener: only paired-device tokens are accepted there, so
    /// exposing the API to a network never exposes the desktop master token.
    companion_only: bool,
    /// Remote code execution controls require an encrypted paired connection.
    secure_transport: bool,
}

#[derive(Debug)]
struct ApiError(StatusCode, String);

impl ApiError {
    fn bad(message: impl Into<String>) -> Self { Self(StatusCode::BAD_REQUEST, message.into()) }
    fn not_found(message: impl Into<String>) -> Self { Self(StatusCode::NOT_FOUND, message.into()) }
    fn unauthorized() -> Self { Self(StatusCode::UNAUTHORIZED, "missing or invalid bearer token".into()) }
    fn forbidden(message: impl Into<String>) -> Self { Self(StatusCode::FORBIDDEN, message.into()) }
    /// Offline-sync conflict: the request's `expectedRevision` is stale (task 194).
    fn conflict(message: impl Into<String>) -> Self { Self(StatusCode::CONFLICT, message.into()) }
}

impl From<rusqlite::Error> for ApiError {
    fn from(value: rusqlite::Error) -> Self { Self(StatusCode::INTERNAL_SERVER_ERROR, value.to_string()) }
}

impl axum::response::IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

#[derive(Deserialize)]
struct WorkspaceRequest { workspace: Option<String> }
/// Releases done tasks that aren't released yet (all of them, one board's, or the given ids): they get
/// `released`, a `released_datetime` (default now) and `releasedInVersion` (default the workspace version).
#[derive(Deserialize)]
struct ReleaseRequest {
    workspace: Option<String>, board_id: Option<i64>, task_ids: Option<Vec<i64>>, version: Option<String>,
    released_datetime: Option<String>, dry_run: Option<bool>,
}
/// Reads the workspace's release version, or sets it when `version` is given (MAJOR.MINOR.PATCH, optionally with a
/// build stamp: MAJOR.MINOR.PATCH.yyyymmddHHMMss).
#[derive(Deserialize)]
struct WorkspaceVersionRequest { workspace: Option<String>, version: Option<String> }
#[derive(Deserialize)]
struct WorkerRunRequest { task_id: Option<i64>, workspace: Option<String>, prompt: Option<String> }

async fn worker_get(headers: HeaderMap, State(state): State<ApiState>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if state.companion_only && !state.secure_transport { return Err(ApiError::forbidden("Enable Encrypted TLS on the desktop companion endpoint for Cline automation.")); }
    Ok(Json(json!({ "config": automation_worker::config().map_err(ApiError::bad)?, "status": automation_worker::status() })))
}
async fn worker_save(headers: HeaderMap, State(state): State<ApiState>, Json(config): Json<automation_worker::WorkerConfig>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if state.companion_only && !state.secure_transport { return Err(ApiError::forbidden("Enable Encrypted TLS on the desktop companion endpoint for Cline automation.")); }
    let config = automation_worker::save(config).map_err(ApiError::bad)?;
    Ok(Json(json!({ "config": config, "status": automation_worker::status() })))
}
async fn worker_run(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<WorkerRunRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if state.companion_only && !state.secure_transport { return Err(ApiError::forbidden("Enable Encrypted TLS on the desktop companion endpoint for Cline automation.")); }
    if req.task_id.is_some_and(|id| id <= 0) { return Err(ApiError::bad("Enter a positive task ID.")); }
    if let Some(expected) = req.workspace.as_deref() {
        let config = automation_worker::config().map_err(ApiError::bad)?;
        if !workspace::same_path_str(expected, &config.workspace) { return Err(ApiError::bad("Worker is configured for a different workspace. Save settings for this workspace first.")); }
    }
    Ok(Json(json!({ "status": automation_worker::start(req.task_id, req.prompt).map_err(ApiError::bad)? })))
}

/// Request to create a project-local configuration file. `replace` defaults
/// to false so API clients cannot overwrite an existing config accidentally.
#[derive(Deserialize)]
struct WriteProjectConfig {
    directory: String,
    workspace: Option<String>,
    replace: Option<bool>,
    author_id: Option<i64>,
    author_name: Option<String>,
}

#[derive(Deserialize)]
/// `template: "default"` also gives the board the default lists (with Done/Doing/On Hold
/// routing) and default tags, like the desktop presets; omitted (or "empty") makes an empty board.
struct CreateBoard { name: String, description: Option<String>, template: Option<String>, workspace: Option<String> }
#[derive(Deserialize)]
struct EditBoard { name: Option<String>, description: Option<String>, auto_assign_suggested_tags: Option<bool>, color_cards_by_first_tag: Option<bool>, workspace: Option<String> }
#[derive(Deserialize)]
struct CreateList { board_id: i64, name: String, workspace: Option<String> }
#[derive(Deserialize)]
struct EditList { name: Option<String>, has_color: Option<bool>, color: Option<String>, workspace: Option<String> }
#[derive(Deserialize)]
struct CreateTask { list_id: i64, name: String, author_id: Option<i64>, workspace: Option<String> }
#[derive(Deserialize)]
struct EditTask {
    name: Option<String>, description: Option<String>, hidden: Option<bool>,
    due_datetime: Option<String>, start_datetime: Option<String>, workspace: Option<String>,
    done: Option<bool>, doing: Option<bool>, on_hold: Option<bool>,
}
#[derive(Deserialize)]
struct MoveTask { list_id: i64, position: Option<i64>, workspace: Option<String>, target_workspace: Option<String> }
/// Moves a list to another board — inside the resolved workspace (no `target_workspace`)
/// or across workspaces. The destination `board_id` refers to a board in the *destination*
/// workspace when crossing.
#[derive(Deserialize)]
struct MoveList { board_id: i64, workspace: Option<String>, target_workspace: Option<String> }
/// Moves an entire board (lists, tags, members and cards included) to another registered
/// workspace; `target_workspace` is required.
#[derive(Deserialize)]
struct MoveBoard { workspace: Option<String>, target_workspace: Option<String> }
#[derive(Deserialize)]
struct CreateComment { message: String, author_id: Option<i64>, workspace: Option<String> }
#[derive(Deserialize)]
struct EditComment { message: String, workspace: Option<String> }
/// Structured finishing comment — the desktop "Reflections" panel as an API payload.
/// The six sections are optional and composed in fixed order; empty or omitted
/// sections are skipped (the UI's "already covered in the task" toggle has no API
/// equivalent - simply omit the section). At least one must be filled. The two
/// toggles mirror the panel's side effects and default to false via the API.
#[derive(Deserialize)]
struct SaveReflections {
    cause: Option<String>, solution: Option<String>, troubles: Option<String>,
    findings: Option<String>, todos: Option<String>, other: Option<String>,
    create_blog_post: Option<bool>, create_follow_up_task: Option<bool>,
    author_id: Option<i64>, workspace: Option<String>,
}
#[derive(Deserialize)]
struct CreateTag { board_id: i64, name: String, color: Option<String>, workspace: Option<String> }
#[derive(Deserialize)]
struct TaskTag { tag_id: i64, workspace: Option<String> }
/// Renames a board tag and/or changes its color (at least one is required).
#[derive(Deserialize)]
struct EditTag { name: Option<String>, color: Option<String>, workspace: Option<String> }
/// Adds a checklist to an existing card.
#[derive(Deserialize)]
struct CreateChecklist { name: String, workspace: Option<String> }
#[derive(Deserialize)]
struct RenameChecklist { name: String, workspace: Option<String> }
/// Adds a todo to an existing checklist.
#[derive(Deserialize)]
struct CreateTodo { name: String, workspace: Option<String> }
/// Renames a todo and/or sets its done state (at least one is required).
#[derive(Deserialize)]
struct EditTodo { name: Option<String>, done: Option<bool>, workspace: Option<String> }
#[derive(Deserialize)]
struct CreateMilestoneCategory { name: String, workspace: Option<String> }
/// Renames a milestone category and/or sets its color (at least one is required).
#[derive(Deserialize)]
struct EditMilestoneCategory { name: Option<String>, color: Option<String>, workspace: Option<String> }
#[derive(Deserialize)]
struct CreateMilestone { category_id: i64, name: String, workspace: Option<String> }
/// Edits a milestone's editable fields (at least one is required); an empty
/// `due_datetime` clears the due date.
#[derive(Deserialize)]
struct EditMilestone { name: Option<String>, description: Option<String>, due_datetime: Option<String>, done: Option<bool>, workspace: Option<String> }
#[derive(Deserialize)]
struct TaskMilestone { milestone_id: i64, workspace: Option<String> }
#[derive(Deserialize)]
struct CreateMember { name: String, description: Option<String>, workspace: Option<String> }
#[derive(Deserialize)]
struct TaskMember { member_id: i64, workspace: Option<String> }
#[derive(Deserialize)]
struct UploadAttachment { name: String, data_base64: String, workspace: Option<String> }

/// Free-form note creation request for the Notes tab.
#[derive(Deserialize)]
struct CreateNote { title: String, content: Option<String>, workspace: Option<String> }

/// Request to create a new workflow database in Taskitty's data directory and register it
/// (mirrors the desktop "New workspace" action). `group_id` / `group_alias` optionally assign
/// the fresh workspace to a named group right away; the alias accepts `web-tools` or
/// `#tk:workspacegroup:web-tools`.
#[derive(Deserialize)]
struct CreateWorkspace {
    name: String,
    #[serde(default)]
    group_id: Option<i64>,
    #[serde(default)]
    group_alias: Option<String>,
}

/// Request to move a registered workspace into (or out of) a named group. The workspace is given
/// by its registered path or stable alias (`#tk:workspace:<alias>`). Exactly one of `group_id`,
/// `group_alias` (the target group) or `ungroup: true` must be provided.
#[derive(Deserialize)]
struct AssignWorkspaceGroup {
    workspace: String,
    #[serde(default)]
    group_id: Option<i64>,
    #[serde(default)]
    group_alias: Option<String>,
    #[serde(default)]
    ungroup: Option<bool>,
}

/// Request to create a named workspace group (folder) in the registry — the API equivalent of
/// the desktop "New folder" action. The optional parent is given by id or stable alias; omit
/// both for a top-level folder.
#[derive(Deserialize)]
struct CreateWorkspaceGroup {
    name: String,
    #[serde(default)]
    parent_id: Option<i64>,
    #[serde(default)]
    parent_alias: Option<String>,
}

/// Request to update a workspace group's optional display style (icon + color) —
/// the API equivalent of restyling a folder head in the desktop sidebar. Each
/// field is tri-state: absent/null leaves that field untouched, an empty string
/// clears it, anything else sets it (icon = short text/emoji, color = `#rrggbb`).
#[derive(Deserialize)]
struct SetGroupStyle {
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    color: Option<String>,
}

/// Markdown export request. `scope` is `"board"`, `"list"` or `"task"`; the
/// matching id (`list_id` / `task_id`) must be present for list/task scope.
/// `format` is `"single"` (one combined file) or `"lists"` (one file per list,
/// board scope only). `filter` accepts any subset of the GUI filter fields
/// (missing = off). `output_dir` is optional; when provided the handler writes
/// files to disk instead of returning them in the response body.
#[derive(Deserialize)]
struct ExportMarkdown {
    board_id: i64,
    scope: ExportScope,
    #[serde(default = "default_export_format")]
    format: ExportFormat,
    list_id: Option<i64>,
    task_id: Option<i64>,
    filter: Option<CardFilter>,
    workspace: Option<String>,
}

/// Variant of ExportMarkdown that writes generated files to disk.
#[derive(Deserialize)]
struct ExportMarkdownSave {
    board_id: i64,
    scope: ExportScope,
    #[serde(default = "default_export_format")]
    format: ExportFormat,
    list_id: Option<i64>,
    task_id: Option<i64>,
    filter: Option<CardFilter>,
    workspace: Option<String>,
    output_dir: Option<String>,
}

fn default_export_format() -> ExportFormat {
    // API/CLI board exports default to one file per list (card 132).
    ExportFormat::Lists
}

/// Accepts either the desktop master token or a paired companion device token.
/// The master token is only honored on the loopback listener (`companion_only`
/// is false); device tokens work on both — the LAN listener never sees the
/// master credential, and a hit refreshes the device's `last_seen_at`.
fn authorize(headers: &HeaderMap, state: &ApiState) -> Result<(), ApiError> {
    let raw = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or("").trim();
    // Accept "Bearer <token>" (the documented form) or a bare token.
    let candidate = match raw.strip_prefix("Bearer ").map(str::to_string).filter(|s| !s.is_empty()) {
        Some(v) => v,
        None if !raw.is_empty() && raw != "Bearer" => raw.to_string(),
        _ => return Err(ApiError::unauthorized()),
    };
    if !state.companion_only && ct_eq(&candidate, &state.token) {
        return Ok(());
    }
    if state.devices.authorize_token(&candidate) {
        return Ok(());
    }
    Err(ApiError::unauthorized())
}

fn token() -> Result<String, ApiError> {
    let path = workspace::api_token_file();
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let existing = existing.trim();
        if !existing.is_empty() { return Ok(existing.to_string()); }
    }
    std::fs::create_dir_all(workspace::data_dir()).map_err(|e| ApiError::bad(e.to_string()))?;
    let mut bytes = [0u8; 32];
    fill(&mut bytes).map_err(|e| ApiError::bad(format!("could not generate API token: {e}")))?;
    let value = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    std::fs::write(&path, format!("{value}\n")).map_err(|e| ApiError::bad(e.to_string()))?;
    Ok(value)
}

fn db_for(explicit: Option<&str>) -> Result<AppDb, ApiError> {
    let registry = workspace::Registry::load(&workspace::registry_file());
    let path = match explicit {
        Some(path) if registry.workspaces.iter().any(|known| workspace::same_path_str(known, path)) => PathBuf::from(path),
        Some(_) => return Err(ApiError::bad("workspace is not registered in Taskitty")),
        None => registry.active.map(PathBuf::from).unwrap_or_else(workspace::default_db_path),
    };
    AppDb::open(&path).map_err(ApiError::from)
}

fn workspace_for_config(explicit: Option<&str>) -> Result<String, ApiError> {
    let registry = workspace::Registry::load(&workspace::registry_file());
    match explicit {
        Some(path) if registry.workspaces.iter().any(|known| workspace::same_path_str(known, path)) => Ok(path.trim().to_string()),
        Some(_) => Err(ApiError::bad("workspace is not registered in Taskitty")),
        None => registry.active.ok_or_else(|| ApiError::bad("no active Taskitty workspace")),
    }
}

/// Serializes read-modify-write cycles on `workspaces.json` across concurrent API requests.
pub(crate) static REGISTRY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Resolves the target group of a request: an explicit id wins, otherwise the stable alias
/// (`#tk:workspacegroup:<alias>` or bare alias). `(None, None)` means "no assignment requested".
fn resolve_group(reg: &workspace::Registry, id: Option<i64>, alias: Option<&str>) -> Result<Option<i64>, ApiError> {
    match (id, alias) {
        (Some(_), Some(_)) => Err(ApiError::bad("pass either an id or an alias, not both")),
        (Some(id), None) => {
            if reg.groups.iter().any(|g| g.id == id) { Ok(Some(id)) } else { Err(ApiError::not_found(format!("no workspace group with id {id}"))) }
        }
        (None, Some(raw)) => {
            let alias = raw.trim().strip_prefix("#tk:workspacegroup:").unwrap_or(raw.trim());
            if alias.is_empty() { return Err(ApiError::bad("groupAlias is empty")); }
            match reg.groups.iter().find(|g| g.alias.eq_ignore_ascii_case(alias)) {
                Some(g) => Ok(Some(g.id)),
                None => {
                    let known: Vec<&str> = reg.groups.iter().map(|g| g.alias.as_str()).collect();
                    Err(ApiError::not_found(format!("no workspace group with alias '{alias}' (known aliases: {})", known.join(", "))))
                }
            }
        }
        (None, None) => Ok(None),
    }
}

/// Resolves a registered workspace by path or stable alias (`#tk:workspace:<alias>` or bare
/// alias). Returns the registry's own spelling of the path.
fn resolve_workspace_path(reg: &workspace::Registry, raw: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if let Some(key) = reg.workspaces.iter().find(|x| workspace::same_path_str(x, trimmed)) {
        return Ok(key.clone());
    }
    let alias = trimmed.strip_prefix("#tk:workspace:").unwrap_or(trimmed);
    if let Some((key, _)) = reg.aliases.iter().find(|(_, a)| a.eq_ignore_ascii_case(alias)) {
        return Ok(key.clone());
    }
    Err(ApiError::not_found(format!("workspace '{trimmed}' is not registered (no matching path or alias)")))
}

fn loaded_task(conn: &crate::sql::Connection, task_id: i64) -> Result<Task, ApiError> {
    let board_id: i64 = conn.query_row(
        "SELECT l.board_id FROM card c JOIN list l ON l.id = c.list_id WHERE c.id = ? AND c.deleted = 0",
        [task_id], |row| row.get(0),
    ).map_err(|_| ApiError::not_found("task not found"))?;
    query::load_board(conn, board_id)?.lists.into_iter().flat_map(|list| list.tasks)
        .find(|task| task.id == task_id).ok_or_else(|| ApiError::not_found("task not found"))
}

/// The server-stamped workflow dates of a card. No request payload supplies any of
/// them (`added_datetime` on creation, `done_datetime` when a flag or board routing
/// marks the card done), so mutation handlers read the row back after the write and
/// echo these values: callers and LLMs get the timestamp the server chose without a
/// follow-up detail read.
struct TaskStamps {
    added: Option<String>,
    edited: Option<String>,
    last_activity: Option<String>,
    done: Option<String>,
}

fn task_stamps(conn: &crate::sql::Connection, task_id: i64) -> Result<TaskStamps, ApiError> {
    let (added, edited, last_activity, done) = conn.query_row(
        "SELECT added_datetime, edited_datetime, last_activity_datetime, done_datetime FROM card WHERE id = ? AND deleted = 0",
        [task_id],
        |r| Ok((
            r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?,
        )),
    ).map_err(ApiError::from)?;
    Ok(TaskStamps { added, edited, last_activity, done })
}

async fn health(headers: HeaderMap, State(state): State<ApiState>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    Ok(Json(json!({ "ok": true, "service": "taskitty-api" })))
}

/// Generates `taskitty.json` in an existing project directory. The workspace
/// must be registered; callers must explicitly opt into replacement.
async fn write_project_config(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<WriteProjectConfig>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if state.companion_only {
        return Err(ApiError::forbidden("project configuration can only be written through the loopback API"));
    }
    let workspace_path = workspace_for_config(req.workspace.as_deref())?;
    let path = workspace::write_project_config(
        &req.directory,
        &workspace_path,
        req.replace.unwrap_or(false),
        req.author_id,
        req.author_name.as_deref(),
    ).map_err(ApiError::bad)?;
    Ok(Json(json!({ "path": path })))
}

/// Lists every named workspace group with its stable alias and parent folder.
async fn workspace_groups(headers: HeaderMap, State(state): State<ApiState>) -> Result<Json<Vec<workspace::WorkspaceGroup>>, ApiError> {
    authorize(&headers, &state)?;
    let reg = workspace::Registry::load(&workspace::registry_file());
    Ok(Json(reg.groups))
}

/// Lists the desktop's registered workspaces for an already paired companion.
/// This exposes names and paths only after device-token authorization; it never
/// makes the workspace registry discoverable on the LAN by itself.
async fn workspaces(headers: HeaderMap, State(state): State<ApiState>) -> Result<Json<Vec<workspace::WorkspaceEntry>>, ApiError> {
    authorize(&headers, &state)?;
    let reg = workspace::Registry::load(&workspace::registry_file());
    let active = reg.active.clone().map(PathBuf::from).unwrap_or_else(workspace::default_db_path);
    Ok(Json(reg.workspaces.iter().map(|path| workspace::entry_for(&reg, path, &active)).collect()))
}

/// Creates a named workspace group in the registry — the API equivalent of the desktop "New
/// folder" action. The optional parent is given by id or stable alias; omit both for a top-level
/// folder. Sibling names are unique (case-insensitive); the stable alias is derived from the name
/// at creation only and never changes when the group is renamed.
async fn create_workspace_group_api(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<CreateWorkspaceGroup>) -> Result<Json<workspace::WorkspaceGroup>, ApiError> {
    authorize(&headers, &state)?;
    if req.name.trim().is_empty() { return Err(ApiError::bad("name is required")); }
    let _guard = REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let reg_file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&reg_file);
    let parent_id = resolve_group(&reg, req.parent_id, req.parent_alias.as_deref())?;
    let group = workspace::create_group(&mut reg, &req.name, parent_id).map_err(ApiError::bad)?;
    reg.save(&reg_file).map_err(ApiError::bad)?;
    Ok(Json(group))
}

/// Updates a group's optional display style (icon + color) — the API equivalent of
/// restyling a folder head in the desktop sidebar. Absent/null fields are left
/// untouched; empty strings clear them.
async fn set_workspace_group_style_api(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<SetGroupStyle>) -> Result<Json<workspace::WorkspaceGroup>, ApiError> {
    authorize(&headers, &state)?;
    let _guard = REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let reg_file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&reg_file);
    let group = workspace::set_group_style(&mut reg, id, req.icon.as_deref(), req.color.as_deref()).map_err(ApiError::bad)?;
    reg.save(&reg_file).map_err(ApiError::bad)?;
    Ok(Json(group))
}

/// Creates a new empty workflow database in Taskitty's data directory and registers it — the API
/// equivalent of the desktop "New workspace" action. A pre-existing file with that name is only
/// adopted when it really is a Taskitty database. Optionally assigns the fresh workspace to a
/// named group by id or stable alias.
async fn create_workspace_api(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<CreateWorkspace>) -> Result<Json<workspace::WorkspaceEntry>, ApiError> {
    authorize(&headers, &state)?;
    if req.name.trim().is_empty() { return Err(ApiError::bad("name is required")); }
    let _guard = REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let safe_name = workspace::sanitize_workspace_name(&req.name);
    let path = workspace::data_dir().join(format!("{safe_name}.sqlite"));
    if !path.exists() {
        // `AppDb::open` applies the Unity DDL, so a fresh file becomes a valid workspace.
        AppDb::open(&path).map_err(|e| ApiError::bad(format!("cannot create {}: {e}", path.display())))?;
    } else {
        workspace::validate_taskitty_db(&path).map_err(ApiError::bad)?;
    }
    let reg_file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&reg_file);
    let path_str = path.to_string_lossy().into_owned();
    if !reg.workspaces.iter().any(|x| workspace::same_path_str(x, &path_str)) {
        reg.workspaces.push(path_str.clone());
    }
    if let Some(group_id) = resolve_group(&reg, req.group_id, req.group_alias.as_deref())? {
        workspace::assign_workspace(&mut reg, &path_str, Some(group_id)).map_err(ApiError::bad)?;
    }
    reg.save(&reg_file).map_err(ApiError::bad)?; // backfills the new workspace's stable alias before writing
    Ok(Json(workspace::entry_for(&reg, &path_str, &workspace::default_db_path())))
}

/// Moves a registered workspace into a named group (or ungroups it with `ungroup: true`). The
/// workspace is given by its registered path or stable alias; the group by id or stable alias.
async fn assign_workspace_group(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<AssignWorkspaceGroup>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let _guard = REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let reg_file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&reg_file);
    let ws_key = resolve_workspace_path(&reg, &req.workspace)?;
    let group_id = if req.ungroup.unwrap_or(false) {
        None
    } else {
        match resolve_group(&reg, req.group_id, req.group_alias.as_deref())? {
            Some(id) => Some(id),
            None => return Err(ApiError::bad("pass groupId or groupAlias (or ungroup: true to remove the assignment)")),
        }
    };
    workspace::assign_workspace(&mut reg, &ws_key, group_id).map_err(ApiError::bad)?;
    reg.save(&reg_file).map_err(ApiError::bad)?;
    let entry = workspace::entry_for(&reg, &ws_key, &workspace::default_db_path());
    Ok(Json(json!({ "path": entry.path, "alias": entry.alias, "groupId": entry.group_id })))
}

async fn boards(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Vec<Board>>, ApiError> {
    authorize(&headers, &state)?;
    let db = db_for(req.workspace.as_deref())?;
    Ok(Json(db.with_conn(|conn| query::list_boards(conn)).map_err(ApiError::from)?))
}

async fn board(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Board>, ApiError> {
    authorize(&headers, &state)?;
    let db = db_for(req.workspace.as_deref())?;
    Ok(Json(db.with_conn(|conn| query::load_board(conn, id)).map_err(ApiError::from)?))
}

async fn create_board(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<CreateBoard>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if req.name.trim().is_empty() { return Err(ApiError::bad("name is required")); }
    let db = db_for(req.workspace.as_deref())?;
    match req.template.as_deref().map(str::trim) {
        None | Some("") | Some("empty") => {
            let id = db.with_conn(|conn| mutate::create_board(conn, &req.name, req.description.as_deref()))?;
            Ok(Json(json!({ "id": id })))
        }
        Some("default") => {
            let made = db.with_conn(|conn| crate::board_preset::create_default_board(conn, &req.name, req.description.as_deref()))
                .map_err(|error| match error {
                    crate::board_preset::PresetError::Template(message) => ApiError(StatusCode::INTERNAL_SERVER_ERROR, message),
                    crate::board_preset::PresetError::Storage(error) => ApiError::from(error),
                })?;
            let named = |items: &[(String, i64)]| items.iter().map(|(name, id)| json!({ "id": id, "name": name })).collect::<Vec<_>>();
            Ok(Json(json!({
                "id": made.board_id,
                "template": "default",
                "lists": named(&made.lists),
                "tags": named(&made.tags),
                "workflow": { "done_list_id": made.workflow.0, "doing_list_id": made.workflow.1, "on_hold_list_id": made.workflow.2 },
            })))
        }
        Some(other) => Err(ApiError::bad(format!("unknown board template {other:?}; use \"default\" or leave it out"))),
    }
}

async fn edit_board(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<EditBoard>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| {
        if let Some(name) = req.name.as_deref() { mutate::rename_board(conn, id, name)?; }
        if req.description.is_some() { conn.execute("UPDATE board SET description = ? WHERE id = ?", rusqlite::params![req.description, id])?; }
        if let Some(enabled) = req.auto_assign_suggested_tags { mutate::set_board_auto_assign_tags(conn, id, enabled)?; }
        if let Some(enabled) = req.color_cards_by_first_tag { mutate::set_board_color_cards_by_first_tag(conn, id, enabled)?; }
        Ok::<_, rusqlite::Error>(())
    })?;
    Ok(Json(json!({ "id": id })))
}

async fn delete_board(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| mutate::remove_board(conn, id))?; Ok(Json(json!({ "id": id })))
}

async fn create_list(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<CreateList>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; if req.name.trim().is_empty() { return Err(ApiError::bad("name is required")); }
    let db = db_for(req.workspace.as_deref())?; let id = db.with_conn(|conn| mutate::add_list(conn, req.board_id, &req.name))?;
    Ok(Json(json!({ "id": id })))
}

async fn edit_list(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<EditList>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    if let Some(name) = req.name.as_deref() { db.with_conn(|conn| mutate::rename_list(conn, id, name))?; }
    // Custom top border color (card 149): `has_color` defaults to "color was provided", so a bare {"color": "#hex"} enables it.
    if req.has_color.is_some() || req.color.is_some() { let has = req.has_color.unwrap_or(true); db.with_conn(|conn| mutate::set_list_color(conn, id, has, req.color.as_deref()))?; }
    Ok(Json(json!({ "id": id })))
}

async fn delete_list(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| mutate::remove_list(conn, id))?; Ok(Json(json!({ "id": id })))
}

/// Every task in one list with full details (tags/members/comments attached) —
/// lets API clients read a board's cards without pulling every other list.
async fn list_tasks(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<List>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    Ok(Json(db.with_conn(|conn| query::list_page(conn, id, 0, i64::MAX)).map_err(ApiError::from)?))
}

/// Renders a Markdown export of the requested scope from the full database
/// graph (never the lazy-loaded UI state), applying the same `CardFilter`
/// semantics as the GUI. Returns one `{ filename, markdown }` object per file:
/// a single combined board file for `"single"`, or one per visible list for
/// `"lists"` (the API/CLI default).
async fn export_markdown(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<ExportMarkdown>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let filter = req.filter.unwrap_or_default();
    let files = db.with_conn(|conn| query::markdown_export(conn, req.board_id, req.scope, req.format, req.list_id, req.task_id, &filter))
        .map_err(ApiError::bad)?;
    let items: Vec<Value> = files.into_iter().map(|(filename, markdown)| json!({ "filename": filename, "markdown": markdown })).collect();
    Ok(Json(json!({ "board_id": req.board_id, "scope": req.scope.to_string(), "format": req.format.to_string(), "files": items })))
}

/// Variant of export_markdown that writes generated files to disk under `output_dir`
/// (defaults to `./markdown-exports`). Returns the saved paths alongside filenames.
async fn export_markdown_save(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<ExportMarkdownSave>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let filter = req.filter.unwrap_or_default();
    let output_dir = safe_export_output_dir(req.workspace.as_deref(), req.output_dir.as_deref())?;
    let files = db.with_conn(|conn| query::markdown_export(conn, req.board_id, req.scope, req.format, req.list_id, req.task_id, &filter))
        .map_err(ApiError::bad)?;
    let mut saved_files: Vec<Value> = vec![];
    for (filename, markdown) in files {
        let path = output_dir.join(&filename);
        std::fs::write(&path, &markdown).map_err(|e| ApiError::bad(format!("cannot write {}: {e}", path.display())))?;
        saved_files.push(json!({ "filename": filename.clone(), "path": path.to_str().unwrap_or_default() }));
    }
    Ok(Json(json!({ "board_id": req.board_id, "scope": req.scope.to_string(), "format": req.format.to_string(), "output_dir": output_dir.to_str().unwrap_or_default(), "saved_files": saved_files })))
}

/// Resolves the only writable destination for API-driven exports. A bearer
/// token authorizes Taskitty data access, not arbitrary writes anywhere on the
/// device; exports therefore stay under the selected project's dedicated
/// `memory-bank/exports` folder. The default root is created on demand, while
/// caller-selected folders must already exist so path traversal cannot create
/// directories outside that root.
fn safe_export_output_dir(workspace_hint: Option<&str>, requested: Option<&str>) -> Result<PathBuf, ApiError> {
    let workspace_path = workspace_for_config(workspace_hint)?;
    let registry = workspace::Registry::load(&workspace::registry_file());
    let project = registry.project_dirs.iter()
        .find(|(known, _)| workspace::same_path_str(known, &workspace_path))
        .map(|(_, project)| PathBuf::from(project))
        .ok_or_else(|| ApiError::bad("the selected workspace has no registered project directory; use the desktop workspace setup first"))?;
    let root = project.join("memory-bank").join("exports");
    std::fs::create_dir_all(&root).map_err(|error| ApiError::bad(format!("cannot create export root: {error}")))?;
    let root = std::fs::canonicalize(&root).map_err(|error| ApiError::bad(format!("cannot resolve export root: {error}")))?;
    let requested = requested.map(str::trim).filter(|path| !path.is_empty());
    let output = match requested {
        None => root.clone(),
        Some(path) => {
            let candidate = PathBuf::from(path);
            if !candidate.is_absolute() {
                return Err(ApiError::bad("output_dir must be an absolute existing path inside the project's memory-bank/exports folder"));
            }
            std::fs::canonicalize(&candidate).map_err(|_| ApiError::bad("output_dir must be an existing directory inside the project's memory-bank/exports folder"))?
        }
    };
    if !output.is_dir() || !output.starts_with(&root) {
        return Err(ApiError::bad("output_dir must stay inside the project's memory-bank/exports folder"));
    }
    Ok(output)
}

/// Progress Reporter text generation endpoint. Filters apply across one selected
/// workspace; the date interval is inclusive at the start and exclusive at the end.
#[derive(Deserialize)]
struct ReportTextRequest {
    pub workspace: Option<String>,
    pub kind: String,
    #[serde(default)]
    pub boards: Vec<i64>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub milestones: Vec<i64>,
    #[serde(default)]
    pub versions: Vec<String>,
    #[serde(default)]
    pub date_from: Option<String>,
    #[serde(default)]
    pub date_to: Option<String>,
    #[serde(default = "default_true")]
    pub include_hidden_cards: bool,
    #[serde(default = "default_true")]
    pub include_hidden_lists: bool,
    #[serde(default)]
    pub prefer_done_message: bool,
    #[serde(default)]
    pub include_upcoming: bool,
}
fn default_true() -> bool { true }

async fn report_text(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<ReportTextRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    // Parse kind from string (frontend sends "progress", "changelog", "roadmap")
    let kind = match req.kind.to_lowercase().as_str() {
        "progress" => ReportKind::Progress,
        "changelog" => ReportKind::Changelog,
        "roadmap" => ReportKind::Roadmap,
        _ => return Err(ApiError::bad("kind must be progress, changelog, or roadmap")),
    };
    // Build filter from request params. Date bounds below are inclusive/exclusive,
    // matching the changelog API's established range semantics.
    let filter = ReportFilter {
        all_boards: req.boards.is_empty(),
        boards: req.boards,
        tags: req.tags,
        milestones: req.milestones,
        versions: req.versions,
        date: String::new(),
        include_upcoming: req.include_upcoming,
        include_hidden_cards: req.include_hidden_cards,
        include_hidden_lists: req.include_hidden_lists,
        prefer_done_message: req.prefer_done_message,
    };
    // Fetch all report tasks and generate text
    let mut rows = db.with_conn(|conn| query::get_report_tasks(conn)).map_err(ApiError::from)?;
    if req.date_from.is_some() || req.date_to.is_some() {
        let in_range = |date: &str| {
            req.date_from.as_deref().is_none_or(|from| date >= from)
                && req.date_to.as_deref().is_none_or(|to| date < to)
        };
        rows.retain(|task| {
            [task.added_datetime.as_deref(), task.done_datetime.as_deref(), task.released_datetime.as_deref()]
                .into_iter().flatten().any(in_range)
        });
    }
    let text = taskitty_model::report_text(kind, &filter, &rows);
    Ok(Json(json!({ "kind": req.kind, "text": text })))
}

/// Creates a task. `added_datetime` is stamped server-side (the request has no field
/// for it), so the fresh timestamps are echoed back and clients never have to supply
/// or re-read them.
async fn create_task(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<CreateTask>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; if req.name.trim().is_empty() { return Err(ApiError::bad("name is required")); }
    let db = db_for(req.workspace.as_deref())?;
    let (id, added_datetime) = db.with_conn(|conn| mutate::add_task_stamped(conn, req.list_id, &req.name, req.author_id))?;
    Ok(Json(json!({
        "id": id,
        // A brand-new card has one server-side stamp for all three workflow dates.
        "added_datetime": added_datetime, "edited_datetime": added_datetime,
        "last_activity_datetime": added_datetime,
    })))
}

async fn edit_task(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<EditTask>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let stamps = db.with_conn(|conn| {
        conn.query_row("SELECT 1 FROM card WHERE id = ? AND deleted = 0", [id], |r| r.get::<_, i64>(0))
            .map_err(|_| ApiError::not_found("task not found"))?;

        // Workflow flags (done/doing/on_hold) go through the desktop's toggle, so the
        // board's Workflow routing moves the card exactly as in the app. A flag that is
        // already on still routes a card left outside its target list; turning a flag
        // off never moves the card.
        for (value, flag) in [
            (req.done, mutate::CardFlag::Done),
            (req.doing, mutate::CardFlag::Doing),
            (req.on_hold, mutate::CardFlag::OnHold),
        ] {
            if let Some(on) = value { mutate::set_card_flag(conn, id, flag, on)?; }
        }

        // Non-workflow fields: still use save_task for name/description/hidden/due.
        let mut task = loaded_task(conn, id)?;
        if let Some(name) = req.name { task.name = name; }
        if let Some(description) = req.description { task.description = Some(description); }
        if let Some(hidden) = req.hidden { task.hidden = hidden; }
        if let Some(due) = req.due_datetime { task.has_due_date = !due.is_empty(); task.due_datetime = (!due.is_empty()).then_some(due); }
        if let Some(start) = req.start_datetime { task.has_start_date = !start.is_empty(); task.start_datetime = (!start.is_empty()).then_some(start); }
        mutate::save_task(conn, &task).map_err(ApiError::from)?;
        // Read the authoritative row back: the flag handling above may have stamped
        // `done_datetime`, and the save just refreshed `edited_datetime`/`last_activity_datetime`.
        task_stamps(conn, id)
    })?;
    Ok(Json(json!({
        "id": id,
        "added_datetime": stamps.added,
        "edited_datetime": stamps.edited,
        "last_activity_datetime": stamps.last_activity,
        // Present once this request marked the card done (cleared when done is turned off),
        // so callers can report the completion time the server chose without re-reading.
        "done_datetime": stamps.done,
    })))
}

async fn release_tasks(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<ReleaseRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    if let Some(version) = req.version.as_deref().filter(|v| !v.trim().is_empty()) {
        if !mutate::is_release_version(version.trim()) { return Err(ApiError::bad("version must be MAJOR.MINOR.PATCH or MAJOR.MINOR.PATCH.yyyymmddHHMMss, e.g. 0.9.0 or 0.11.0.20261208013000")); }
    }
    let dry_run = req.dry_run.unwrap_or(false);
    let (version, when, tasks) = db.with_conn(|conn| {
        mutate::release_done_tasks(conn, req.board_id, req.task_ids.as_deref(), req.version.as_deref(), req.released_datetime.as_deref(), dry_run)
            .map_err(|error| match error {
                crate::sql::Error::InvalidQuery => ApiError::bad("released_datetime must be an ISO date or timestamp"),
                other => ApiError::from(other),
            })
    })?;
    Ok(Json(json!({
        "version": version,
        "released_datetime": when,
        "dry_run": dry_run,
        "count": tasks.len(),
        "tasks": tasks.iter().map(|t| json!({ "id": t.id, "name": t.name, "board_id": t.board_id })).collect::<Vec<_>>(),
    })))
}

async fn workspace_version_api(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<WorkspaceVersionRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let version = db.with_conn(|conn| match req.version.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        Some(version) if mutate::is_release_version(version) => mutate::set_workspace_version(conn, version).map_err(ApiError::from),
        Some(_) => Err(ApiError::bad("version must be MAJOR.MINOR.PATCH or MAJOR.MINOR.PATCH.yyyymmddHHMMss, e.g. 0.9.0 or 0.11.0.20261208013000")),
        None => crate::query::workspace_version(conn).map_err(ApiError::from),
    })?;
    Ok(Json(json!({ "version": version })))
}

/// Agent context for one workspace: global SOUL.md and USER.md plus the
/// workspace's project system prompt, and one combined Markdown document
/// agents read before they start work. Read-only.
async fn agent_context_api(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let context = db.with_conn(|conn| crate::agent_context::load(conn)).map_err(ApiError::from)?;
    let markdown = crate::agent_context::combined_markdown(&context);
    Ok(Json(json!({
        "markdown": markdown,
        "soul_md": context.soul_md, "user_md": context.user_md, "project_prompt": context.project_prompt,
        "soul_path": context.soul_path, "user_path": context.user_path,
    })))
}

/// An agent's edit to its context: `target` user (USER.md), soul (SOUL.md) or
/// project (this workspace's prompt); `mode` replace (default, a rewrite) or
/// append (a note under "## Notes").
#[derive(Deserialize)]
struct AgentContextUpdate { workspace: Option<String>, target: String, content: String, mode: Option<String> }

/// Rewrites one agent context document, or appends a note to it, and returns
/// the document as it is now.
async fn agent_context_update_api(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<AgentContextUpdate>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let target = crate::agent_context::Target::parse(&req.target).map_err(ApiError::bad)?;
    let mode = crate::agent_context::UpdateMode::parse(req.mode.as_deref()).map_err(ApiError::bad)?;
    let text = db.with_conn(|conn| crate::agent_context::update(conn, target, mode, &req.content)).map_err(ApiError::bad)?;
    Ok(Json(json!({ "target": req.target.trim().to_ascii_lowercase(), "content": text, "bytes": text.len() })))
}

async fn delete_task(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| mutate::delete_task(conn, id))?; Ok(Json(json!({ "id": id })))
}

/// Opens both databases for a cross-workspace move and returns them together with the
/// destination's registry path. The source is `src` (or the active/default workspace when
/// omitted); the destination must be an explicitly registered workspace, and it may not be
/// the same database as the source — use the regular endpoints for that.
fn xws_pair(src: Option<&str>, dst_raw: &str) -> Result<(AppDb, AppDb, String), ApiError> {
    let registry = workspace::Registry::load(&workspace::registry_file());
    let dst_path = resolve_workspace_path(&registry, dst_raw)?;
    let src_db = db_for(src)?;
    if workspace::same_path_str(&src_db.path.to_string_lossy(), &dst_path) {
        return Err(ApiError::bad("source and target are the same workspace"));
    }
    let dst_db = AppDb::open(std::path::Path::new(&dst_path)).map_err(ApiError::from)?;
    Ok((src_db, dst_db, dst_path))
}

/// Moves a task to another list at dense index `position` (None => end of list). Without
/// `target_workspace` both lists live in the same workspace and the desktop move semantics
/// apply: affected lists are renumbered and the target board's workflow routing may update
/// the card's state afterwards. With `target_workspace`, the task is copied into that
/// registered workspace — comments, checklists, attachments, tags and members included —
/// and removed from the source; `list_id` then refers to a list in the *destination*
/// workspace. Returns the new task id when it changed.
async fn move_task_api(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<MoveTask>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if let Some(dst_raw) = req.target_workspace.as_deref() {
        let (src_db, dst_db, dst_path) = xws_pair(req.workspace.as_deref(), dst_raw)?;
        src_db.with_conn(|c| c.query_row("SELECT id FROM card WHERE id = ? AND deleted = 0", [id], |r| r.get::<_, i64>(0)))
            .map_err(|_| ApiError::not_found("task not found"))?;
        dst_db.with_conn(|c| c.query_row("SELECT id FROM list WHERE id = ? AND deleted = 0", [req.list_id], |r| r.get::<_, i64>(0)))
            .map_err(|_| ApiError::not_found(format!("list {} not found in target workspace", req.list_id)))?;
        let links_dropped = src_db.with_conn(|c| crate::links::links_leaving(c, &[id]))?;
        let new_id = {
            let s = src_db.conn();
            let mut d = dst_db.conn();
            xworkspace::move_task(&s, id, &mut d, req.list_id).map_err(ApiError::from)
        }?;
        return Ok(Json(json!({ "id": new_id, "listId": req.list_id, "workspace": dst_path, "links_dropped": links_dropped })));
    }
    let db = db_for(req.workspace.as_deref())?;
    let stamps = db.with_conn(|conn| {
        conn.query_row("SELECT id FROM card WHERE id = ? AND deleted = 0", [id], |r| r.get::<_, i64>(0))
            .map_err(|_| ApiError::not_found("task not found"))?;
        conn.query_row("SELECT id FROM list WHERE id = ?", [req.list_id], |r| r.get::<_, i64>(0))
            .map_err(|_| ApiError::not_found(format!("list {} not found", req.list_id)))?;
        mutate::move_task(conn, id, req.list_id, req.position).map_err(ApiError::from)?;
        task_stamps(conn, id)
    })?;
    Ok(Json(json!({
        "id": id, "listId": req.list_id,
        // Board routing can mark the card done on this move (stamping `done_datetime`
        // server-side), so the move reports the dates it owns.
        "done_datetime": stamps.done, "last_activity_datetime": stamps.last_activity,
    })))
}

/// Moves a list to another board. Without `target_workspace` the move stays inside the
/// resolved workspace and all cards travel with it (desktop semantics). With
/// `target_workspace`, the list is recreated in that registered workspace — every card
/// copied as a full task, comments, checklists, attachments, tags and members included —
/// and removed from the source; `board_id` then refers to a board in the *destination*
/// workspace. Returns the new list id when it changed.
async fn move_list_api(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<MoveList>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if let Some(dst_raw) = req.target_workspace.as_deref() {
        let (src_db, dst_db, dst_path) = xws_pair(req.workspace.as_deref(), dst_raw)?;
        src_db.with_conn(|c| c.query_row("SELECT id FROM list WHERE id = ? AND deleted = 0", [id], |r| r.get::<_, i64>(0)))
            .map_err(|_| ApiError::not_found(format!("list {id} not found")))?;
        dst_db.with_conn(|c| c.query_row("SELECT id FROM board WHERE id = ? AND deleted = 0", [req.board_id], |r| r.get::<_, i64>(0)))
            .map_err(|_| ApiError::not_found(format!("board {} not found in target workspace", req.board_id)))?;
        let links_dropped = src_db.with_conn(|c| links_leaving_scope(c, "SELECT id FROM card WHERE list_id = ? AND deleted = 0", id))?;
        let new_list = {
            let s = src_db.conn();
            let mut d = dst_db.conn();
            xworkspace::move_list(&s, id, &mut d, req.board_id).map_err(ApiError::from)
        }?;
        return Ok(Json(json!({ "id": new_list, "boardId": req.board_id, "workspace": dst_path, "links_dropped": links_dropped })));
    }
    let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| {
        conn.query_row("SELECT id FROM list WHERE id = ?", [id], |r| r.get::<_, i64>(0))
            .map_err(|_| ApiError::not_found(format!("list {id} not found")))?;
        mutate::move_list_to_board(conn, id, req.board_id).map_err(ApiError::from)
    })?;
    Ok(Json(json!({ "id": id, "boardId": req.board_id })))
}

/// Moves an entire board — lists, tags, members and every card with its comments,
/// checklists and attachments — to another registered workspace. Workflow rules are
/// remapped onto the copied lists; a rule whose target list did not travel is disabled so
/// it cannot point at a foreign id. Returns the new board id in the destination.
async fn move_board_api(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<MoveBoard>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let dst_raw = req.target_workspace.as_deref().ok_or_else(|| ApiError::bad("targetWorkspace is required to move a board"))?;
    let (src_db, dst_db, dst_path) = xws_pair(req.workspace.as_deref(), dst_raw)?;
    src_db.with_conn(|c| c.query_row("SELECT id FROM board WHERE id = ? AND deleted = 0", [id], |r| r.get::<_, i64>(0)))
        .map_err(|_| ApiError::not_found(format!("board {id} not found")))?;
    let links_dropped = src_db.with_conn(|c| links_leaving_scope(c,
        "SELECT c.id FROM card c JOIN list l ON l.id = c.list_id WHERE l.board_id = ? AND c.deleted = 0 AND l.deleted = 0", id))?;
    let new_board = {
        let s = src_db.conn();
        let mut d = dst_db.conn();
        xworkspace::move_board(&s, id, &mut d).map_err(ApiError::from)
    }?;
    Ok(Json(json!({ "id": new_board, "workspace": dst_path, "links_dropped": links_dropped })))
}

/// Task links that a cross-workspace move loses: those from the cards `cards_sql`
/// selects (one `?` bound to `scope_id`) to cards that stay behind.
fn links_leaving_scope(conn: &crate::sql::Connection, cards_sql: &str, scope_id: i64) -> Result<usize, rusqlite::Error> {
    let mut st = conn.prepare(cards_sql)?;
    let ids = st.query_map([scope_id], |r| r.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?;
    crate::links::links_leaving(conn, &ids)
}

// --- Connections graph and task links (task #341) ---------------------------------

#[derive(Deserialize)]
struct GraphRequest {
    workspace: Option<String>,
    #[serde(default)]
    filter: taskitty_model::GraphFilter,
    /// `taskitty` (default) or `graphify` (Graphify node-link `graph.json`).
    format: Option<String>,
}

/// The workspace's Connections graph. With `format: "graphify"` the answer is a
/// Graphify `graph.json` document, capped to Graphify's viewer limit unless the
/// filter asks for fewer nodes.
async fn graph_api(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<GraphRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let db = db_for(req.workspace.as_deref())?;
    let mut filter = req.filter;
    match req.format.as_deref().unwrap_or("taskitty") {
        "taskitty" => {
            let graph = db.with_conn(|conn| crate::graph::build_graph(conn, &filter))?;
            Ok(Json(serde_json::to_value(graph).map_err(|e| ApiError::bad(e.to_string()))?))
        }
        "graphify" => {
            let cap = crate::graph::graphify::GRAPHIFY_MAX_NODES;
            filter.max_nodes = Some(filter.max_nodes.unwrap_or(cap).min(cap));
            let (graph, version) = db.with_conn(|conn| -> Result<_, rusqlite::Error> {
                Ok((crate::graph::build_graph(conn, &filter)?, crate::query::workspace_version(conn)?))
            })?;
            Ok(Json(crate::graph::graphify::to_graphify(&graph, &version)))
        }
        other => Err(ApiError::bad(format!("unknown format {other:?}: use taskitty or graphify"))),
    }
}

/// 404 for a task id with no row, so an agent can tell a typo from "no links".
/// Trashed tasks still answer: their links stay listed until removed.
fn require_task_row(conn: &crate::sql::Connection, id: i64) -> Result<(), ApiError> {
    let found: i64 = conn.query_row("SELECT COUNT(*) FROM card WHERE id = ?", [id], |r| r.get(0))?;
    if found == 0 { Err(ApiError::not_found(format!("task {id} not found"))) } else { Ok(()) }
}

/// A task's links, seen from that task.
async fn task_links_api(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| require_task_row(conn, id))?;
    let links = db.with_conn(|conn| crate::links::list_task_links(conn, id)).map_err(ApiError::bad)?;
    Ok(Json(json!({ "task_id": id, "links": links })))
}

/// Tasks this task references and tasks referencing it (`#tk:task` in text).
async fn task_mentions_api(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| require_task_row(conn, id))?;
    let mentions = db.with_conn(|conn| crate::graph::task_mentions(conn, id))?;
    Ok(Json(serde_json::to_value(mentions).map_err(|e| ApiError::bad(e.to_string()))?))
}

#[derive(Deserialize)]
struct AddLinkRequest { workspace: Option<String>, from: i64, to: i64, kind: String }

/// Adds a task link; a link the rules refuse is a 400 carrying the rule's sentence.
async fn add_link_api(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<AddLinkRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let kind = taskitty_model::TaskLinkKind::parse(&req.kind)
        .ok_or_else(|| ApiError::bad(format!("unknown link kind {:?}: use blocks, related, parent or follow_up", req.kind)))?;
    let db = db_for(req.workspace.as_deref())?;
    let id = db.with_conn(|conn| crate::links::add_task_link(conn, req.from, req.to, kind)).map_err(ApiError::bad)?;
    Ok(Json(json!({ "id": id, "from": req.from, "to": req.to, "kind": kind })))
}

async fn remove_link_api(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| crate::links::remove_task_link(conn, id)).map_err(ApiError::not_found)?;
    Ok(Json(json!({ "id": id })))
}

/// Single-task read: the full task object plus its list name and board id, so
/// API clients can discover comment ids without pulling a whole board.
async fn task_detail(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let (list_name, board_id) = db.with_conn(|conn| conn.query_row(
        "SELECT l.name, l.board_id FROM card c JOIN list l ON l.id = c.list_id WHERE c.id = ? AND c.deleted = 0",
        [id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
    )).map_err(|_| ApiError::not_found("task not found"))?;
    let task = db.with_conn(|conn| loaded_task(conn, id))?;
    Ok(Json(json!({ "id": id, "board_id": board_id, "list_name": list_name, "task": task })))
}

/// The side effects of applying a finishing reflection through the API.
struct ReflectionOutcome {
    comment_id: i64,
    follow_up_task_id: Option<i64>,
    blog_note_id: Option<i64>,
    todo_task_ids: Vec<i64>,
}

/// Saves a structured finishing comment (the desktop Reflections panel) through the API:
/// composes the filled sections in fixed order into `Title: text` lines and stores them as
/// one card comment. Mirrors the panel's side effects - an optional follow-up card in the
/// same list (description from Todos, falling back to Other), a blog draft note in Notes
/// carrying the composed text, and one new task per non-empty Todos line in the list the
/// card currently sits in (call this before marking done, so that is the source list).
async fn save_reflections(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<SaveReflections>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    // Same section order as the desktop panel (Unity "Reflections" port).
    let sections: [(&str, Option<&str>); 6] = [
        ("Cause", req.cause.as_deref().map(str::trim)),
        ("Solution", req.solution.as_deref().map(str::trim)),
        ("Troubles", req.troubles.as_deref().map(str::trim)),
        ("Findings", req.findings.as_deref().map(str::trim)),
        ("Todos", req.todos.as_deref().map(str::trim)),
        ("Other", req.other.as_deref().map(str::trim)),
    ];
    let filled: Vec<(&str, &str)> = sections.iter()
        .filter_map(|(title, text)| text.filter(|t| !t.is_empty()).map(|t| (*title, t)))
        .collect();
    if filled.is_empty() { return Err(ApiError::bad("at least one reflection section is required")); }
    let note_text = filled.iter().map(|(title, text)| format!("{title}: {text}")).collect::<Vec<_>>().join("\n");

    let db = db_for(req.workspace.as_deref())?;
    if let Some(member_id) = req.author_id {
        let known: i64 = db.with_conn(|conn| conn.query_row(
            "SELECT COUNT(*) FROM member WHERE id = ?", [member_id], |r| r.get(0),
        ))?;
        if known == 0 { return Err(ApiError::bad(format!("unknown author_id {member_id}"))); }
    }
    let ReflectionOutcome { comment_id, follow_up_task_id, blog_note_id, todo_task_ids } = db.with_conn(|conn| -> Result<ReflectionOutcome, ApiError> {
        let task = loaded_task(conn, id)?;
        // The completion note is stored as a card comment - the Progress Report convention.
        let comment_id = mutate::add_comment_with_author(conn, id, &note_text, req.author_id)?;
        // Todos become real tasks in the list the card was in when this request arrived
        // (the CLI convention calls reflections before `done`, so that is the source list),
        // unless that list is a workflow routing target such as Doing: new work nobody has
        // started goes to the board's Normal Priority list then (see follow_up_list_id).
        let follow_up_list = mutate::follow_up_list_id(conn, task.list_id)?;
        let mut todo_task_ids: Vec<i64> = vec![];
        if let Some(todos) = filled.iter().find(|(title, _)| *title == "Todos").map(|(_, text)| (*text).to_string()) {
            for title in taskitty_model::parse_todo_lines(&todos) {
                let new_id = mutate::add_task_with_author(conn, follow_up_list, &title, req.author_id)?;
                // Every task a reflection creates remembers where it came from (Connections view).
                // Best-effort like the desktop path: the tasks are already created, so a
                // failed link must not turn the whole reflection into an error.
                let _ = crate::links::add_task_link(conn, new_id, id, taskitty_model::TaskLinkKind::FollowUp);
                todo_task_ids.push(new_id);
            }
        }
        // Optional follow-up card in the same list; its description carries Todos (or Other).
        let mut follow_up_task_id: Option<i64> = None;
        if req.create_follow_up_task.unwrap_or(false) {
            let name = format!("Follow-up: {}", task.name);
            let new_id = mutate::add_task_with_author(conn, follow_up_list, &name, req.author_id)?;
            let _ = crate::links::add_task_link(conn, new_id, id, taskitty_model::TaskLinkKind::FollowUp);
            let description = filled.iter().find(|(title, _)| *title == "Todos")
                .or_else(|| filled.iter().find(|(title, _)| *title == "Other"))
                .map(|(_, text)| (*text).to_string());
            if let Some(description) = description {
                let mut follow_up = loaded_task(conn, new_id)?;
                follow_up.description = Some(description);
                mutate::save_task(conn, &follow_up)?;
            }
            follow_up_task_id = Some(new_id);
        }
        // Optional blog draft saved to Notes with the composed note as content.
        let mut blog_note_id: Option<i64> = None;
        if req.create_blog_post.unwrap_or(false) {
            let title = format!("{} — blog draft", task.name);
            blog_note_id = Some(mutate::create_note(conn, &title, Some(&note_text))?);
        }
        Ok(ReflectionOutcome { comment_id, follow_up_task_id, blog_note_id, todo_task_ids })
    })?;
    Ok(Json(json!({ "task_id": id, "comment_id": comment_id, "follow_up_task_id": follow_up_task_id, "blog_note_id": blog_note_id, "todo_task_ids": todo_task_ids })))
}

/// Adds a card comment. `author_id` names the author explicitly (e.g. from a
/// project config); without it the first member of the database is used, same
/// as the desktop app.
async fn create_comment(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<CreateComment>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if req.message.trim().is_empty() { return Err(ApiError::bad("message is required")); }
    let db = db_for(req.workspace.as_deref())?;
    let present = db.with_conn(|conn| conn.query_row(
        "SELECT 1 FROM card WHERE id = ? AND deleted = 0", [id], |r| r.get::<_, i64>(0),
    )).is_ok();
    if !present { return Err(ApiError::not_found("task not found")); }
    if let Some(member_id) = req.author_id {
        let known: i64 = db.with_conn(|conn| conn.query_row(
            "SELECT COUNT(*) FROM member WHERE id = ?", [member_id], |r| r.get(0),
        ))?;
        if known == 0 { return Err(ApiError::bad(format!("unknown author_id {member_id}"))); }
    }
    let comment_id = db.with_conn(|conn| mutate::add_comment_with_author(conn, id, &req.message, req.author_id))?;
    Ok(Json(json!({ "id": comment_id })))
}

/// Edits a comment's message and stamps `edited_datetime`. 404s when the id is unknown.
async fn edit_comment(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<EditComment>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if req.message.trim().is_empty() { return Err(ApiError::bad("message is required")); }
    let db = db_for(req.workspace.as_deref())?;
    let changed = db.with_conn(|conn| mutate::edit_comment(conn, id, &req.message))?;
    if changed == 0 { return Err(ApiError::not_found("comment not found")); }
    Ok(Json(json!({ "id": id })))
}

async fn delete_comment(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let removed = db.with_conn(|conn| mutate::delete_comment(conn, id))?;
    if removed == 0 { return Err(ApiError::not_found("comment not found")); }
    Ok(Json(json!({ "id": id })))
}

/// Creates a free-form note for the Notes tab (not a task). The note is stored in the `note` table
/// and will be visible in the desktop app's Notes view / Blog Posts tab.
async fn create_note_api(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<CreateNote>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; if req.title.trim().is_empty() { return Err(ApiError::bad("title is required")); }
    let db = db_for(req.workspace.as_deref())?;
    let id = db.with_conn(|conn| mutate::create_note(conn, req.title.trim(), req.content.as_deref()))?;
    Ok(Json(json!({ "id": id })))
}

fn decode_attachment(req: &UploadAttachment) -> Result<Vec<u8>, ApiError> {
    if req.name.trim().is_empty() { return Err(ApiError::bad("attachment name is required")); }
    let bytes = STANDARD.decode(req.data_base64.as_bytes()).map_err(|_| ApiError::bad("attachment data must be base64"))?;
    if bytes.is_empty() { return Err(ApiError::bad("attachment data is required")); }
    // Screenshots and design previews are modest PNGs; retain a hard limit so
    // local automation cannot accidentally put huge arbitrary blobs in SQLite.
    if bytes.len() > 20 * 1024 * 1024 { return Err(ApiError::bad("attachment exceeds the 20 MiB limit")); }
    Ok(bytes)
}

/// Uploads a card attachment and makes it the card cover.
async fn attach_task(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<UploadAttachment>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let bytes = decode_attachment(&req)?;
    let db = db_for(req.workspace.as_deref())?;
    let attachment_id = db.with_conn(|conn| {
        let attachment_id = mutate::add_attachment(conn, id, req.name.trim(), &bytes)?;
        mutate::set_card_cover(conn, id, Some(attachment_id))?;
        Ok::<_, rusqlite::Error>(attachment_id)
    }).map_err(|error| if matches!(error, rusqlite::Error::QueryReturnedNoRows) { ApiError::not_found("task not found") } else { ApiError::from(error) })?;
    Ok(Json(json!({ "task_id": id, "attachment_id": attachment_id, "cover": true })))
}

/// Uploads a file attachment for an existing task comment.
async fn attach_comment(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<UploadAttachment>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let bytes = decode_attachment(&req)?;
    let db = db_for(req.workspace.as_deref())?;
    let attachment_id = db.with_conn(|conn| mutate::add_comment_attachment(conn, id, req.name.trim(), &bytes))
        .map_err(|error| if matches!(error, rusqlite::Error::QueryReturnedNoRows) { ApiError::not_found("comment not found") } else { ApiError::from(error) })?;
    Ok(Json(json!({ "comment_id": id, "attachment_id": attachment_id })))
}

/// Workspace media library (card 71): unlinked image attachments reusable as blog covers.
async fn media_list(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Vec<MediaItem>>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    Ok(Json(db.with_conn(|conn| query::media_library(conn))?))
}

/// Uploads an image to the workspace media library. Only known image formats are accepted.
async fn media_upload(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<UploadAttachment>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let bytes = decode_attachment(&req)?;
    if query::image_mime(&bytes).is_none() { return Err(ApiError::bad("only image files (PNG, JPEG, GIF or WebP) can be added to the media library")); }
    let db = db_for(req.workspace.as_deref())?;
    let id = db.with_conn(|conn| mutate::add_media_item(conn, req.name.trim(), &bytes))?;
    Ok(Json(json!({ "id": id })))
}

/// One media item's raw bytes with a sniffed Content-Type (for CLI/LLM image downloads).
async fn media_get(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Response, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let item = db.with_conn(|conn| query::media_bytes(conn, id))?
        .ok_or_else(|| ApiError::not_found("media item not found"))?;
    let mime = query::image_mime(&item.1).unwrap_or("application/octet-stream");
    Ok(([(CONTENT_TYPE, mime.to_string())], item.1).into_response())
}

/// Removes a media-library item. 404 when unknown or still linked to cards/comments/notes.
async fn media_delete(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let removed = db.with_conn(|conn| mutate::remove_media_item(conn, id))?;
    if !removed { return Err(ApiError::not_found("media item not found")); }
    Ok(Json(json!({ "id": id })))
}

async fn tags(headers: HeaderMap, State(state): State<ApiState>, Path(board_id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Vec<Tag>>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    Ok(Json(db.with_conn(|conn| Ok::<_, rusqlite::Error>(query::load_board(conn, board_id)?.tags))?))
}
async fn create_tag(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<CreateTag>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; if req.name.trim().is_empty() { return Err(ApiError::bad("name is required")); }
    let db = db_for(req.workspace.as_deref())?; let id = db.with_conn(|conn| mutate::create_tag(conn, req.board_id, req.name.trim(), req.color.as_deref()))?;
    Ok(Json(json!({"id": id})))
}
async fn add_task_tag(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<TaskTag>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?; let tag_id = db.with_conn(|conn| mutate::add_tag_to_card(conn, id, req.tag_id))?; Ok(Json(json!({"task_id":id,"tag_id":tag_id})))
}
async fn remove_task_tag(headers: HeaderMap, State(state): State<ApiState>, Path((id, tag_id)): Path<(i64, i64)>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?; db.with_conn(|conn| mutate::remove_tag_from_card(conn, id, tag_id))?; Ok(Json(json!({"task_id":id,"tag_id":tag_id})))
}

/// Renames a board tag and/or changes its color. The current row is loaded first so the
/// Unity estimated-completion fields survive `save_tag`'s full-row write. 404s when unknown.
async fn edit_tag(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<EditTag>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if req.name.as_deref().map(str::trim).unwrap_or("").is_empty() && req.color.is_none() { return Err(ApiError::bad("provide name and/or color")); }
    let db = db_for(req.workspace.as_deref())?;
    // Load the current row so `save_tag`'s full-row write preserves the Unity
    // estimated-completion fields this request does not touch.
    let mut tag: Tag = db.with_conn(|conn| conn.query_row(
        "SELECT id, name, color, useEstimatedCompletionDuration, minEstimatedCompletionTimeUnit, \
         minEstimatedCompletionTime, maxEstimatedCompletionTimeUnit, maxEstimatedCompletionTime \
         FROM tag WHERE id = ? AND deleted = 0",
        [id], |r| Ok(Tag {
            id: r.get(0)?, name: r.get(1)?, color: r.get(2)?,
            use_estimated_completion_duration: r.get::<_, i64>(3)?.ne(&0),
            min_estimated_completion_time_unit: r.get(4)?,
            min_estimated_completion_time: r.get(5)?,
            max_estimated_completion_time_unit: r.get(6)?,
            max_estimated_completion_time: r.get(7)?,
            ..Default::default()
        }),
    )).map_err(|_| ApiError::not_found("tag not found"))?;
    if let Some(name) = req.name.as_deref().filter(|n| !n.trim().is_empty()) { tag.name = name.to_string(); }
    if let Some(color) = req.color.clone() { tag.color = Some(color); }
    db.with_conn(|conn| mutate::save_tag(conn, &tag))?;
    Ok(Json(json!({ "id": id })))
}

/// Removes a board tag and (via FK cascade on `card_tag`) its links to cards. 404s when unknown.
async fn delete_tag(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let known: i64 = db.with_conn(|conn| conn.query_row("SELECT COUNT(*) FROM tag WHERE id = ?", [id], |r| r.get(0)))?;
    if known == 0 { return Err(ApiError::not_found("tag not found")); }
    db.with_conn(|conn| mutate::remove_tag(conn, id))?;
    Ok(Json(json!({ "id": id })))
}

/// Adds a checklist to an existing card.
async fn create_checklist(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<CreateChecklist>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; if req.name.trim().is_empty() { return Err(ApiError::bad("name is required")); }
    let db = db_for(req.workspace.as_deref())?;
    let present = db.with_conn(|conn| conn.query_row(
        "SELECT 1 FROM card WHERE id = ? AND deleted = 0", [id], |r| r.get::<_, i64>(0),
    )).is_ok();
    if !present { return Err(ApiError::not_found("task not found")); }
    let checklist_id = db.with_conn(|conn| mutate::add_checklist(conn, id, req.name.trim()))?;
    Ok(Json(json!({ "id": checklist_id })))
}

/// Renames a checklist. 404s when the id is unknown.
async fn rename_checklist_api(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<RenameChecklist>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; if req.name.trim().is_empty() { return Err(ApiError::bad("name is required")); }
    let db = db_for(req.workspace.as_deref())?;
    let known: i64 = db.with_conn(|conn| conn.query_row("SELECT COUNT(*) FROM checklist WHERE id = ?", [id], |r| r.get(0)))?;
    if known == 0 { return Err(ApiError::not_found("checklist not found")); }
    db.with_conn(|conn| mutate::rename_checklist(conn, id, req.name.trim()))?;
    Ok(Json(json!({ "id": id })))
}

/// Removes a checklist and (via FK cascade) its todos. 404s when the id is unknown.
async fn delete_checklist(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let known: i64 = db.with_conn(|conn| conn.query_row("SELECT COUNT(*) FROM checklist WHERE id = ?", [id], |r| r.get(0)))?;
    if known == 0 { return Err(ApiError::not_found("checklist not found")); }
    db.with_conn(|conn| mutate::remove_checklist(conn, id))?;
    Ok(Json(json!({ "id": id })))
}

/// Adds a todo to an existing checklist.
async fn create_todo(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<CreateTodo>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; if req.name.trim().is_empty() { return Err(ApiError::bad("name is required")); }
    let db = db_for(req.workspace.as_deref())?;
    let present = db.with_conn(|conn| conn.query_row(
        "SELECT 1 FROM checklist WHERE id = ?", [id], |r| r.get::<_, i64>(0),
    )).is_ok();
    if !present { return Err(ApiError::not_found("checklist not found")); }
    let todo_id = db.with_conn(|conn| mutate::add_todo(conn, id, req.name.trim()))?;
    Ok(Json(json!({ "id": todo_id })))
}

/// Renames a todo and/or sets its done state. 404s when the id is unknown.
async fn edit_todo(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<EditTodo>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if req.name.as_deref().map(str::trim).unwrap_or("").is_empty() && req.done.is_none() { return Err(ApiError::bad("provide name and/or done")); }
    let db = db_for(req.workspace.as_deref())?;
    let current_done: bool = db.with_conn(|conn| conn.query_row(
        "SELECT done FROM todo WHERE id = ?", [id], |r| r.get::<_, i64>(0),
    )).map(|v| v != 0).map_err(|_| ApiError::not_found("todo not found"))?;
    if let Some(name) = req.name.as_deref().filter(|n| !n.trim().is_empty()) {
        db.with_conn(|conn| mutate::rename_todo(conn, id, name))?;
    }
    if req.done == Some(!current_done) {
        db.with_conn(|conn| mutate::toggle_todo(conn, id))?;
    }
    Ok(Json(json!({ "id": id, "done": req.done.unwrap_or(current_done) })))
}

/// Removes a todo. 404s when the id is unknown.
async fn delete_todo(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let known: i64 = db.with_conn(|conn| conn.query_row("SELECT COUNT(*) FROM todo WHERE id = ?", [id], |r| r.get(0)))?;
    if known == 0 { return Err(ApiError::not_found("todo not found")); }
    db.with_conn(|conn| mutate::remove_todo(conn, id))?;
    Ok(Json(json!({ "id": id })))
}

/// Lists every milestone category with its milestones (the read side of the desktop panel).
async fn milestones_list(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Vec<MilestoneCategory>>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    Ok(Json(db.with_conn(|conn| query::load_milestones(conn))?))
}

/// Creates a milestone category.
async fn create_milestone_category(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<CreateMilestoneCategory>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; if req.name.trim().is_empty() { return Err(ApiError::bad("name is required")); }
    let db = db_for(req.workspace.as_deref())?;
    let id = db.with_conn(|conn| mutate::add_milestone_category(conn, req.name.trim()))?;
    Ok(Json(json!({ "id": id })))
}

/// Renames a milestone category and/or sets its color. 404s when the id is unknown.
async fn edit_milestone_category(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<EditMilestoneCategory>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if req.name.as_deref().map(str::trim).unwrap_or("").is_empty() && req.color.is_none() { return Err(ApiError::bad("provide name and/or color")); }
    let db = db_for(req.workspace.as_deref())?;
    let current_name: String = db.with_conn(|conn| conn.query_row(
        "SELECT name FROM milestonecategory WHERE id = ?", [id], |r| r.get(0),
    )).map_err(|_| ApiError::not_found("milestone category not found"))?;
    let name = req.name.as_deref().filter(|n| !n.trim().is_empty()).unwrap_or(&current_name).to_string();
    db.with_conn(|conn| mutate::update_milestone_category(conn, id, &name, req.color.as_deref()))?;
    Ok(Json(json!({ "id": id })))
}

/// Removes a milestone category and (via FK cascade) its milestones and card links. 404s when unknown.
async fn delete_milestone_category(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let known: i64 = db.with_conn(|conn| conn.query_row("SELECT COUNT(*) FROM milestonecategory WHERE id = ?", [id], |r| r.get(0)))?;
    if known == 0 { return Err(ApiError::not_found("milestone category not found")); }
    db.with_conn(|conn| mutate::remove_milestone_category(conn, id))?;
    Ok(Json(json!({ "id": id })))
}

/// Creates a milestone inside an existing category.
async fn create_milestone(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<CreateMilestone>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; if req.name.trim().is_empty() { return Err(ApiError::bad("name is required")); }
    let db = db_for(req.workspace.as_deref())?;
    let present = db.with_conn(|conn| conn.query_row(
        "SELECT 1 FROM milestonecategory WHERE id = ?", [req.category_id], |r| r.get::<_, i64>(0),
    )).is_ok();
    if !present { return Err(ApiError::not_found("milestone category not found")); }
    let id = db.with_conn(|conn| mutate::add_milestone(conn, req.category_id, req.name.trim()))?;
    Ok(Json(json!({ "id": id })))
}

/// Edits a milestone's name, description, due date and/or done state. 404s when the id is unknown.
async fn edit_milestone(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<EditMilestone>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if req.name.as_deref().map(str::trim).unwrap_or("").is_empty() && req.description.is_none() && req.due_datetime.is_none() && req.done.is_none() {
        return Err(ApiError::bad("provide name, description, due_datetime and/or done"));
    }
    let db = db_for(req.workspace.as_deref())?;
    let mut milestone: Milestone = db.with_conn(|conn| conn.query_row(
        "SELECT id, category_id, name, description, hasDueDate, due_datetime, done FROM milestone WHERE id = ?",
        [id], |r| Ok(Milestone {
            id: r.get(0)?, category_id: r.get(1)?, name: r.get(2)?, description: r.get(3)?,
            has_due_date: r.get::<_, i64>(4)?.ne(&0), due_datetime: r.get(5)?, done: r.get::<_, i64>(6)?.ne(&0),
            tasks: Vec::new(), ..Default::default()
        }),
    )).map_err(|_| ApiError::not_found("milestone not found"))?;
    if let Some(name) = req.name.as_deref().filter(|n| !n.trim().is_empty()) { milestone.name = name.to_string(); }
    if let Some(description) = req.description.clone() { milestone.description = Some(description); }
    if let Some(due) = req.due_datetime.clone() {
        milestone.has_due_date = !due.is_empty();
        milestone.due_datetime = if due.is_empty() { None } else { Some(due) };
    }
    if let Some(done) = req.done { milestone.done = done; }
    db.with_conn(|conn| mutate::save_milestone(conn, &milestone))?;
    Ok(Json(json!({ "id": id, "done": milestone.done })))
}

/// Removes a milestone and (via FK cascade on `card_milestone`) its card links. 404s when unknown.
async fn delete_milestone(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let known: i64 = db.with_conn(|conn| conn.query_row("SELECT COUNT(*) FROM milestone WHERE id = ?", [id], |r| r.get(0)))?;
    if known == 0 { return Err(ApiError::not_found("milestone not found")); }
    db.with_conn(|conn| mutate::remove_milestone(conn, id))?;
    Ok(Json(json!({ "id": id })))
}

/// Links a card to a milestone (the desktop panel's "add card" action). 404s on unknown ids.
async fn add_task_milestone(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<TaskMilestone>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let present = db.with_conn(|conn| conn.query_row(
        "SELECT 1 FROM card WHERE id = ? AND deleted = 0", [id], |r| r.get::<_, i64>(0),
    )).is_ok();
    if !present { return Err(ApiError::not_found("task not found")); }
    let known: i64 = db.with_conn(|conn| conn.query_row(
        "SELECT COUNT(*) FROM milestone WHERE id = ?", [req.milestone_id], |r| r.get(0),
    ))?;
    if known == 0 { return Err(ApiError::not_found("milestone not found")); }
    db.with_conn(|conn| mutate::link_card_to_milestone(conn, id, req.milestone_id))?;
    Ok(Json(json!({ "task_id": id, "milestone_id": req.milestone_id })))
}

/// Unlinks a card from a milestone (no-op when not linked).
async fn remove_task_milestone(headers: HeaderMap, State(state): State<ApiState>, Path((id, milestone_id)): Path<(i64, i64)>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| mutate::unlink_card_from_milestone(conn, id, milestone_id))?;
    Ok(Json(json!({ "task_id": id, "milestone_id": milestone_id })))
}

/// All members of the selected workspace. Avatar BLOBs are stripped: they exist
/// for the desktop member manager's preview and would bloat API responses.
async fn members(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Vec<Member>>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let mut list = db.with_conn(|conn| mutate::list_members(conn))?;
    for member in &mut list { member.avatar = None; }
    Ok(Json(list))
}
async fn create_member(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<CreateMember>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; if req.name.trim().is_empty() { return Err(ApiError::bad("name is required")); }
    let db = db_for(req.workspace.as_deref())?; let id = db.with_conn(|conn| mutate::create_member(conn, req.name.trim(), req.description.as_deref()))?;
    Ok(Json(json!({"id": id})))
}
async fn add_task_member(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<TaskMember>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?; db.with_conn(|conn| mutate::add_member_to_card(conn, id, req.member_id))?; Ok(Json(json!({"task_id":id,"member_id":req.member_id})))
}
async fn remove_task_member(headers: HeaderMap, State(state): State<ApiState>, Path((id, member_id)): Path<(i64, i64)>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?; db.with_conn(|conn| mutate::remove_member_from_card(conn, id, member_id))?; Ok(Json(json!({"task_id":id,"member_id":member_id})))
}

/// Assigns a member to a board (no-ops when already assigned).
async fn add_board_member(headers: HeaderMap, State(state): State<ApiState>, Path(board_id): Path<i64>, Json(req): Json<TaskMember>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?; db.with_conn(|conn| mutate::add_member_to_board(conn, board_id, req.member_id))?; Ok(Json(json!({"board_id":board_id,"member_id":req.member_id})))
}
async fn remove_board_member(headers: HeaderMap, State(state): State<ApiState>, Path((board_id, member_id)): Path<(i64, i64)>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?; db.with_conn(|conn| mutate::remove_member_from_board(conn, board_id, member_id))?; Ok(Json(json!({"board_id":board_id,"member_id":member_id})))
}

// ---------------------------------------------------------------------------
// Companion pairing + offline sync (task 194)
// ---------------------------------------------------------------------------

/// Opt-in LAN endpoint for the Android companion app. Disabled by default so
/// the API stays loopback-only; enabling it persists here and starts a second
/// listener that only paired devices can reach. The transport is plain HTTP on
/// the LAN (`mode() == "lan"`) or TLS with a self-signed certificate
/// (`mode() == "tls"`), which keeps pairing tokens off the wire in cleartext.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct CompanionConfig {
    pub enabled: bool,
    #[serde(default = "default_companion_bind")]
    pub bind_address: String,
    #[serde(default = "default_companion_port")]
    pub port: u16,
    /// PEM certificate for the TLS transport. Both paths must be set together;
    /// unusable material prevents the companion listener from starting.
    #[serde(default)]
    pub tls_cert_path: Option<String>,
    /// PEM private key matching `tls_cert_path`.
    #[serde(default)]
    pub tls_key_path: Option<String>,
}

fn default_companion_bind() -> String { "0.0.0.0".to_string() }
fn default_companion_port() -> u16 { 38_474 }

impl Default for CompanionConfig {
    fn default() -> Self {
        Self { enabled: false, bind_address: default_companion_bind(), port: default_companion_port(), tls_cert_path: None, tls_key_path: None }
    }
}

impl CompanionConfig {
    /// `"lan"` (plain HTTP) or `"tls"`. A partial TLS configuration remains
    /// visibly TLS-requested and is rejected during listener setup rather than
    /// silently becoming a plaintext endpoint.
    pub fn mode(&self) -> &'static str {
        if self.tls_cert_path.is_some() || self.tls_key_path.is_some() { "tls" } else { "lan" }
    }

    /// The persisted TLS material, when configured. Partial TLS configuration
    /// is invalid: serving plain HTTP in that case would expose pairing tokens.
    pub fn tls(&self) -> Result<Option<CompanionTls>, String> {
        match (&self.tls_cert_path, &self.tls_key_path) {
            (Some(cert), Some(key)) => Ok(Some(CompanionTls { cert_path: cert.clone(), key_path: key.clone() })),
            (None, None) => Ok(None),
            _ => Err("both the companion TLS certificate and private key must be configured".into()),
        }
    }
}

/// PEM certificate + key pair the companion listener serves over TLS with.
#[derive(Debug, Clone)]
pub struct CompanionTls { pub cert_path: String, pub key_path: String }

/// Where the opt-in companion settings live (beside the API token).
pub fn companion_config_path() -> PathBuf { workspace::data_dir().join("api-companion.json") }

/// Loads the persisted companion config; a missing or corrupt file means "off".
pub fn load_companion_config() -> CompanionConfig {
    std::fs::read_to_string(companion_config_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Persists the companion config. The file holds no secrets (just bind/port and
/// cert paths), but is still written with owner-only permissions where the OS supports it.
pub fn save_companion_config(config: &CompanionConfig) -> Result<(), String> {
    let json = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    write_private_file(&companion_config_path(), &json)
}

/// Default location of the companion TLS material (beside the API token).
pub fn companion_tls_paths() -> (PathBuf, PathBuf) {
    let dir = workspace::data_dir();
    (dir.join("api-companion-cert.pem"), dir.join("api-companion-key.pem"))
}

/// Best-effort discovery of the machine's primary non-loopback IPv4 address: a UDP
/// socket "connects" (no packets are sent) to a public endpoint and the OS picks
/// the local address it would route through. Used for the advertised URL and the
/// self-signed certificate's SAN list.
pub fn primary_lan_ipv4() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    let _ = socket.connect("8.8.8.8:80");
    Some(socket.local_addr().ok()?.ip().to_string())
}

/// Returns the companion TLS paths, generating a self-signed certificate when the
/// pair does not exist yet (task 194). The cert covers `localhost`, loopback and
/// the machine's primary LAN address; phones must trust it once (Android: install
/// the cert or accept the risk in the companion app). Existing files are left
/// untouched so a user-supplied certificate keeps working. rcgen's default
/// validity window (1975–4096) means the pair never expires in practice.
pub fn ensure_companion_tls_cert() -> Result<(PathBuf, PathBuf), String> {
    let (cert_path, key_path) = companion_tls_paths();
    if cert_path.is_file() && key_path.is_file() {
        return Ok((cert_path, key_path));
    }

    use rcgen::{CertificateParams, DnType, KeyPair};

    // `new` parses each entry: IP literals become IP SANs, everything else a DNS name.
    let mut sans = vec!["localhost".to_string(), "127.0.0.1".to_string()];
    if let Some(ip) = primary_lan_ipv4() {
        sans.push(ip);
    }
    let mut params = CertificateParams::new(sans).map_err(|e| format!("could not build the companion certificate parameters: {e}"))?;
    params.distinguished_name.push(DnType::CommonName, "Taskitty companion");

    let key_pair = KeyPair::generate().map_err(|e| format!("could not generate the companion TLS key: {e}"))?;
    let cert = params.self_signed(&key_pair).map_err(|e| format!("could not sign the companion certificate: {e}"))?;

    if let Some(parent) = cert_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    write_private_file(&cert_path, &cert.pem()).map_err(|e| format!("could not write the companion certificate: {e}"))?;
    write_private_file(&key_path, &key_pair.serialize_pem()).map_err(|e| format!("could not write the companion key: {e}"))?;
    Ok((cert_path, key_path))
}

/// Pins rustls' process-level crypto provider to ring (task 194). The workspace
/// is built so exactly one provider is enabled, but if dependency feature
/// unification ever enables several, auto-detection panics on first use — an
/// explicit install makes the failure mode a no-op instead. Safe to call often:
/// once a provider is installed, later calls are ignored.
fn install_crypto_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Builds a rustls server config from PEM files (task 194). No client
/// certificates are requested — device authorization happens with bearer tokens.
pub fn load_companion_server_config(cert_path: &str, key_path: &str) -> Result<rustls::ServerConfig, String> {
    install_crypto_provider();
    use std::io::BufReader;

    let mut cert_reader = BufReader::new(
        std::fs::File::open(cert_path).map_err(|e| format!("cannot open TLS certificate {}: {e}", cert_path))?,
    );
    let certs: Vec<rustls::pki_types::CertificateDer<'static>> = rustls_pemfile::certs(&mut cert_reader)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("invalid PEM certificate in {cert_path}: {e}"))?;
    if certs.is_empty() { return Err(format!("no certificates found in {cert_path}")); }

    let mut key_reader = BufReader::new(
        std::fs::File::open(key_path).map_err(|e| format!("cannot open TLS key {}: {e}", key_path))?,
    );
    let Some(key) = rustls_pemfile::private_key(&mut key_reader)
        .map_err(|e| format!("invalid PEM private key in {key_path}: {e}"))?
    else { return Err(format!("no private key found in {key_path}")); };

    rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| format!("could not build the companion TLS config: {e}"))
}

/// Writes `bytes` to `path` atomically (temp file + rename) with owner-only
/// permissions where the OS supports it.
fn write_private_file(path: &PathBuf, bytes: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("cannot replace {}: {e}", path.display()))?;
    Ok(())
}

/// A paired companion device. `token` is the only credential accepted by the LAN
/// listener; it is never logged and never returned to the desktop UI (it is shown
/// once, on the phone's pairing page).
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct CompanionDevice {
    pub id: String,
    pub name: String,
    pub token: String,
    pub created_at: String,
    #[serde(default)]
    pub last_seen_at: Option<String>,
}

#[derive(Debug, Default, serde::Deserialize, serde::Serialize)]
struct CompanionFile {
    /// Legacy pre-expiry code format. It is deliberately not accepted after
    /// upgrading: without a creation timestamp it cannot be safely bounded.
    #[serde(default)]
    pairing_code: Option<String>,
    /// One-time pairing session currently accepted by `/v1/pair`.
    #[serde(default)]
    pairing: Option<PairingSession>,
    #[serde(default)]
    devices: Vec<CompanionDevice>,
}

/// SHA-256 of the leaf certificate DER, formatted for a human to compare while
/// pairing. This is public certificate identity, never a key or device token.
pub fn companion_tls_fingerprint(cert_path: &str) -> Result<String, String> {
    use std::io::BufReader;
    let mut reader = BufReader::new(std::fs::File::open(cert_path).map_err(|e| format!("cannot open TLS certificate {cert_path}: {e}"))?);
    let cert = rustls_pemfile::certs(&mut reader).next()
        .ok_or_else(|| format!("no certificates found in {cert_path}"))?
        .map_err(|e| format!("invalid PEM certificate in {cert_path}: {e}"))?;
    Ok(Sha256::digest(cert.as_ref()).iter().map(|byte| format!("{byte:02X}")).collect::<Vec<_>>().join(":"))
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
struct PairingSession {
    code: String,
    expires_at_ms: i64,
    failed_attempts: u8,
}

const PAIRING_CODE_TTL_MS: i64 = 5 * 60 * 1000;
const MAX_PAIRING_ATTEMPTS: u8 = 5;

fn now_ms() -> i64 { chrono::Utc::now().timestamp_millis() }

/// File-backed registry of paired companion devices plus the active one-time
/// pairing code. Shared by both listeners through an `Arc`; every operation
/// re-reads and re-writes the file under a process-wide lock so the desktop UI
/// and the API stay consistent without in-memory state.
pub struct CompanionStore { path: PathBuf }

static COMPANION_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl CompanionStore {
    pub fn new(path: PathBuf) -> Self { Self { path } }

    /// Default location for the device registry (beside the API token).
    pub fn default_path() -> PathBuf { workspace::data_dir().join("api-companion-devices.json") }

    fn load(&self) -> Result<CompanionFile, String> {
        match std::fs::read_to_string(&self.path) {
            Ok(raw) => serde_json::from_str(&raw).map_err(|e| format!("corrupt companion device store: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(CompanionFile::default()),
            Err(e) => Err(format!("cannot read {}: {e}", self.path.display())),
        }
    }

    fn save(&self, file: &CompanionFile) -> Result<(), String> {
        write_private_file(&self.path, &serde_json::to_string_pretty(file).map_err(|e| e.to_string())?)
    }

    /// The pairing code currently on offer (None when not pairing). Read-only.
    pub fn active_pairing_code(&self) -> Result<Option<String>, String> {
        let _guard = COMPANION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut file = self.load()?;
        // A legacy bare code has no safe TTL, so invalidate it on read.
        if file.pairing_code.take().is_some() { self.save(&file)?; }
        if file.pairing.as_ref().is_some_and(|pairing| pairing.expires_at_ms <= now_ms()) {
            file.pairing = None;
            self.save(&file)?;
        }
        Ok(file.pairing.map(|pairing| pairing.code))
    }

    /// Cancels the pairing flow: the pending code stops working immediately.
    pub fn clear_pairing_code(&self) -> Result<(), String> {
        let _guard = COMPANION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut file = self.load()?;
        if file.pairing_code.is_some() || file.pairing.is_some() {
            file.pairing_code = None;
            file.pairing = None;
            self.save(&file)?;
        }
        Ok(())
    }

    /// Rotates the one-time pairing code and returns it in `XXXX-XXXX` display form.
    pub fn rotate_pairing_code(&self) -> Result<String, String> {
        let _guard = COMPANION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut file = self.load()?;
        let raw = random_hex(4)?; // 32 bits of entropy plus a 5-minute TTL
        file.pairing_code = None;
        file.pairing = Some(PairingSession { code: raw.clone(), expires_at_ms: now_ms() + PAIRING_CODE_TTL_MS, failed_attempts: 0 });
        self.save(&file)?;
        Ok(format!("{}-{}", &raw[..4], &raw[4..]))
    }

    /// Consumes the pairing code and registers `name` as a new device. The code is
    /// single-use: once paired (or cleared) it stops working, so a leaked QR or
    /// screenshot cannot be replayed later.
    pub fn pair_device(&self, presented_code: &str, name: &str) -> Result<CompanionDevice, String> {
        let _guard = COMPANION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut file = self.load()?;
        // Never accept pre-TTL legacy state after an upgrade.
        file.pairing_code = None;
        // Stored codes are lowercase hex; normalize the presented code (which may be
        // typed or scanned in any case, with or without the display dash) before compare.
        let presented = presented_code.replace('-', "").to_ascii_lowercase();
        let Some(pairing) = file.pairing.as_mut() else {
            return Err("invalid or expired pairing code".to_string());
        };
        if pairing.expires_at_ms <= now_ms() {
            file.pairing = None;
            self.save(&file)?;
            return Err("invalid or expired pairing code".to_string());
        }
        if !ct_eq(&pairing.code, &presented) {
            pairing.failed_attempts = pairing.failed_attempts.saturating_add(1);
            if pairing.failed_attempts >= MAX_PAIRING_ATTEMPTS { file.pairing = None; }
            self.save(&file)?;
            return Err("invalid or expired pairing code".to_string());
        }
        file.pairing = None;
        let device = CompanionDevice {
            id: random_hex(8)?,
            name: sanitize_device_name(name),
            token: random_hex(32)?, // 256-bit bearer, valid on the LAN listener only
            created_at: crate::db::now_utc(),
            last_seen_at: None,
        };
        file.devices.push(device.clone());
        self.save(&file)?;
        Ok(device)
    }

    /// Checks a candidate token against the paired devices (constant-time compare).
    /// A hit refreshes `last_seen_at` best-effort.
    pub fn authorize_token(&self, candidate: &str) -> bool {
        let _guard = COMPANION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut file = match self.load() { Ok(f) => f, Err(_) => return false };
        let hit = file.devices.iter().any(|d| ct_eq(&d.token, candidate));
        if hit {
            for device in &mut file.devices {
                if ct_eq(&device.token, candidate) {
                    device.last_seen_at = Some(crate::db::now_utc());
                }
            }
            let _ = self.save(&file); // best-effort; the auth result does not depend on it
        }
        hit
    }

    /// Removes a paired device by id (revocation). Returns true when something was removed.
    pub fn revoke_device(&self, id: &str) -> Result<bool, String> {
        let _guard = COMPANION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut file = self.load()?;
        let before = file.devices.len();
        file.devices.retain(|d| d.id != id);
        if file.devices.len() == before { return Ok(false); }
        self.save(&file)?;
        Ok(true)
    }

    /// All paired devices (tokens included — callers must not leak them to logs or UI).
    pub fn list_devices(&self) -> Result<Vec<CompanionDevice>, String> {
        let _guard = COMPANION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        Ok(self.load()?.devices)
    }
}

fn sanitize_device_name(name: &str) -> String {
    let cleaned: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
    if cleaned.trim().is_empty() { "Android companion".to_string() } else { cleaned.trim().to_string() }
}

/// `n` random bytes as lowercase hex (pairing codes, device ids, tokens).
fn random_hex(bytes: usize) -> Result<String, String> {
    random_hex_with(bytes, |buf| fill(buf).map_err(|error| format!("secure randomness unavailable: {error}")))
}

/// Small injectable seam keeps entropy failure testable without ever accepting
/// a non-cryptographic fallback in production pairing/token paths.
fn random_hex_with(
    bytes: usize,
    fill_bytes: impl FnOnce(&mut [u8]) -> Result<(), String>,
) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    fill_bytes(&mut buf)?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

/// Constant-time string compare so token/code checks do not leak timing.
fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() { return false; }
    let mut diff = 0u8;
    for x in a.iter().zip(b) { diff |= x.0 ^ x.1; }
    diff == 0
}

/// Idempotency journal for offline sync (task 194): maps client-supplied
/// mutation ids to the response they originally produced, so a retried request
/// replays the original result instead of duplicating work. Bounded to the most
/// recent `MAX_MUTATION_ENTRIES` entries.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
struct MutationEntry { id: String, workspace: String, response: Value, at: String }

const MAX_MUTATION_ENTRIES: usize = 500;

pub struct MutationStore { path: PathBuf }

impl MutationStore {
    pub fn new(path: PathBuf) -> Self { Self { path } }

    /// Default location for the idempotency journal (beside the API token).
    pub fn default_path() -> PathBuf { workspace::data_dir().join("api-mutations.json") }

    fn load(&self) -> Vec<MutationEntry> {
        std::fs::read_to_string(&self.path).ok()
            .and_then(|raw| serde_json::from_str::<Vec<MutationEntry>>(&raw).ok())
            .unwrap_or_default()
    }

    /// The response originally produced for `id` in this workspace (None = unseen).
    pub fn lookup(&self, workspace: &str, id: &str) -> Option<Value> {
        self.load().into_iter()
            .find(|e| e.id == id && workspace::same_path_str(&e.workspace, workspace))
            .map(|e| e.response)
    }

    /// Records a successful mutation (newest last; oldest entries are trimmed).
    fn record(&self, entry: MutationEntry) {
        let _guard = SYNC_STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(parent) = self.path.parent() { let _ = std::fs::create_dir_all(parent); }
        let mut entries = self.load();
        entries.push(entry);
        if entries.len() > MAX_MUTATION_ENTRIES {
            let excess = entries.len() - MAX_MUTATION_ENTRIES;
            entries.drain(..excess);
        }
        // Best-effort journal: a lost entry only means one retry re-applies.
        let _ = std::fs::write(&self.path, serde_json::to_string(&entries).unwrap_or_default());
    }
}

/// One recorded change in a workspace's revision feed.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct RevisionChange { pub rev: u64, pub method: String, pub path: String }

const MAX_REVISION_CHANGES: usize = 500;

/// Per-workspace revision counter + bounded change feed (task 194). Offline
/// clients send `expectedRevision` with mutations (stale → 409) and pull what
/// they missed through `/v1/changes`.
#[derive(Debug, Default, serde::Deserialize, serde::Serialize)]
struct WorkspaceRevision { revision: u64, changes: Vec<RevisionChange> }

pub struct RevisionLog { path: PathBuf }

static SYNC_STORE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl RevisionLog {
    pub fn new(path: PathBuf) -> Self { Self { path } }

    /// Default location for the revision log (beside the API token).
    pub fn default_path() -> PathBuf { workspace::data_dir().join("api-revisions.json") }

    fn load(&self) -> std::collections::BTreeMap<String, WorkspaceRevision> {
        std::fs::read_to_string(&self.path).ok()
            .and_then(|raw| serde_json::from_str::<std::collections::BTreeMap<String, WorkspaceRevision>>(&raw).ok())
            .unwrap_or_default()
    }

    fn save(&self, map: &std::collections::BTreeMap<String, WorkspaceRevision>) {
        // Best-effort journal: a lost update only weakens conflict detection.
        let _ = std::fs::write(&self.path, serde_json::to_string(map).unwrap_or_default());
    }

    /// Current revision for a workspace (0 when it has never been mutated through the API).
    pub fn current(&self, workspace: &str) -> u64 {
        self.load().get(workspace).map(|w| w.revision).unwrap_or(0)
    }

    /// Records one successful synced mutation and returns the new revision.
    pub fn bump(&self, workspace: &str, method: &str, path: &str) -> u64 {
        let _guard = SYNC_STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(parent) = self.path.parent() { let _ = std::fs::create_dir_all(parent); }
        let mut map = self.load();
        let entry = map.entry(workspace.to_string()).or_default();
        entry.revision += 1;
        entry.changes.push(RevisionChange { rev: entry.revision, method: method.to_string(), path: path.to_string() });
        if entry.changes.len() > MAX_REVISION_CHANGES {
            let excess = entry.changes.len() - MAX_REVISION_CHANGES;
            entry.changes.drain(..excess);
        }
        let new_revision = entry.revision;
        self.save(&map);
        new_revision
    }

    /// Changes recorded after `since` (exclusive), oldest first.
    pub fn since(&self, workspace: &str, since: u64) -> Vec<RevisionChange> {
        self.load().get(workspace)
            .map(|w| w.changes.iter().filter(|c| c.rev > since).cloned().collect())
            .unwrap_or_default()
    }
}

/// Offline-sync middleware (task 194). The protocol is opt-in per request via
/// body fields, so plain reads and legacy clients pass through untouched:
/// - `clientMutationId` → duplicate requests replay the stored response instead of re-applying;
/// - `expectedRevision` → stale revisions are rejected with 409 before any write;
/// - on success a synced mutation bumps the workspace revision (returned in the
///   response as `revision`) and is journaled for later replays.
///
/// `/v1/pair` is excluded entirely: pairing is code-gated before any token exists.
async fn offline_sync_middleware(
    State(state): State<ApiState>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path().to_string();
    if !path.starts_with("/v1/") || path == "/v1/pair" {
        return Ok(next.run(Request::from_parts(parts, body)).await);
    }

    // Buffer the body so we can inspect sync fields and hand a fresh copy to the handler.
    let bytes = axum::body::to_bytes(body, usize::MAX)
        .await
        .map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("failed to read request body: {e}")))?;
    let parsed: Option<Value> = if !bytes.is_empty() { serde_json::from_slice(&bytes).ok() } else { None };
    let client_id = parsed.as_ref().and_then(|v| v.get("clientMutationId")).and_then(Value::as_str).map(str::to_string);
    let expected_revision = parsed.as_ref().and_then(|v| v.get("expectedRevision")).and_then(Value::as_u64);

    // Rebuild the downstream request with a fresh body (the original was consumed above).
    let mut downstream = Request::from_parts(parts, Body::empty());
    *downstream.body_mut() = Body::from(bytes.clone());

    if client_id.is_none() && expected_revision.is_none() {
        return Ok(next.run(downstream).await); // plain request: handlers self-auth
    }

    authorize(downstream.headers(), &state)?;

    let method = downstream.method().clone();
    let workspace_hint = parsed.as_ref().and_then(|v| v.get("workspace")).and_then(Value::as_str);
    let workspace_key = resolve_workspace_key(workspace_hint)?;

    if let Some(id) = &client_id {
        if let Some(stored) = state.mutations.lookup(&workspace_key, id) {
            let mut replayed = stored;
            if let Some(obj) = replayed.as_object_mut() { obj.insert("replayed".to_string(), json!(true)); }
            return Ok(Json(replayed).into_response());
        }
    }

    if let Some(expected) = expected_revision {
        let current = state.revisions.current(&workspace_key);
        if expected != current {
            return Err(ApiError::conflict(format!("revision conflict: workspace is at revision {current}, request expected {expected}")));
        }
    }

    let response = next.run(downstream).await;
    if !(200..300).contains(&response.status().as_u16()) {
        return Ok(response); // failures never advance the revision or journal
    }

    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("failed to buffer response: {e}")))?;
    let mut value: Value = if bytes.is_empty() { json!({}) } else { serde_json::from_slice(&bytes).unwrap_or(json!(String::from_utf8_lossy(&bytes))) };
    let revision = state.revisions.bump(&workspace_key, method.as_ref(), &path);
    if let Some(obj) = value.as_object_mut() { obj.insert("revision".to_string(), json!(revision)); }
    if let Some(id) = &client_id {
        state.mutations.record(MutationEntry { id: id.clone(), workspace: workspace_key, response: value.clone(), at: crate::db::now_utc() });
    }
    Ok(Json(value).into_response())
}

/// Resolves the workspace a synced mutation applies to (explicit field or the
/// active/default one) and enforces the same registration boundary as [`db_for`].
/// The returned key always uses the registry's own spelling so that different
/// casings of the same path share one revision line.
fn resolve_workspace_key(explicit: Option<&str>) -> Result<String, ApiError> {
    let registry = workspace::Registry::load(&workspace::registry_file());
    let key = match explicit.map(str::trim).filter(|s| !s.is_empty()) {
        Some(path) => registry.workspaces.iter().find(|known| workspace::same_path_str(known, path))
            .cloned()
            .ok_or_else(|| ApiError::bad("workspace is not registered in Taskitty"))?,
        None => registry.active.clone().unwrap_or_else(|| workspace::default_db_path().to_string_lossy().into_owned()),
    };
    Ok(key)
}

/// Change feed for offline sync (task 194): lists mutations recorded after
/// `since` so an offline client can pull what it missed. Auth like every other
/// route; reading never advances the revision.
#[derive(Deserialize)]
struct ChangesRequest {
    #[serde(default)]
    workspace: Option<String>,
    #[serde(default)]
    since: u64,
}

async fn changes(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<ChangesRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let key = resolve_workspace_key(req.workspace.as_deref())?;
    Ok(Json(json!({ "revision": state.revisions.current(&key), "changes": state.revisions.since(&key, req.since) })))
}

/// Browser-facing pairing flow (task 194): a phone scans the desktop's QR code,
/// its camera app opens this URL, the one-time code is consumed and an HTML page
/// shows the new device token with a copy button. The token appears only on that
/// page — never in logs or any other API response.
async fn pair_get(Query(params): Query<std::collections::HashMap<String, String>>, State(state): State<ApiState>) -> Result<Response, ApiError> {
    let code = params.get("code").cloned().unwrap_or_default();
    let name = params.get("deviceName").cloned().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Android companion".to_string());
    match state.devices.pair_device(&code, &name) {
        Ok(device) => Ok(pair_success_page(&device)),
        Err(message) => Err(ApiError(StatusCode::UNAUTHORIZED, message)),
    }
}

/// Programmatic pairing for scripts and the future in-app flow: same single-use
/// code as the browser flow, JSON response carrying the one-time device token.
#[derive(Deserialize)]
struct PairRequest {
    code: String,
    #[serde(default, alias = "deviceName")]
    device_name: Option<String>,
}

async fn pair_post(State(state): State<ApiState>, Json(req): Json<PairRequest>) -> Result<Json<Value>, ApiError> {
    let name = req.device_name.as_deref().unwrap_or("Android companion");
    match state.devices.pair_device(&req.code, name) {
        Ok(device) => Ok(Json(json!({ "token": device.token, "deviceId": device.id, "name": device.name }))),
        Err(message) => Err(ApiError(StatusCode::UNAUTHORIZED, message)),
    }
}

fn pair_success_page(device: &CompanionDevice) -> Response {
    let name = html_escape(&device.name);
    let token = html_escape(&device.token);
    let body = format!(
        r#"<!doctype html>
<html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Taskitty pairing</title>
<style>body{{font-family:system-ui,sans-serif;background:#0f1115;color:#e6e9ef;display:flex;min-height:100vh;margin:0;align-items:center;justify-content:center}}.card{{max-width:420px;padding:32px;border-radius:16px;background:#171a21;border:1px solid #262b36;text-align:center}}h1{{font-size:20px;margin:0 0 8px}}p{{color:#9aa3b2;font-size:14px;line-height:1.5}}code#token{{display:block;background:#0c0e12;border:1px solid #262b36;border-radius:10px;padding:14px;font-size:13px;word-break:break-all;margin:18px 0;color:#7fd1a8}}button{{background:#4f8cff;border:0;color:#fff;padding:10px 18px;border-radius:10px;font-size:14px;cursor:pointer}}.ok{{color:#7fd1a8}}</style></head>
<body><div class="card">
<h1>Paired with Taskitty</h1>
<p><strong>{name}</strong> is now paired. Copy this token and paste it into the Android app's API token field (Settings → Automation).</p>
<code id="token">{token}</code>
<button onclick="navigator.clipboard.writeText(document.getElementById('token').textContent).then(()=>this.textContent='Copied')">Copy token</button>
<p class="ok">The pairing code is single-use and has been consumed.</p>
</div></body></html>"#
    );
    Response::builder()
        .header("content-type", "text/html; charset=utf-8")
        .body(Body::from(body))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// QR SVG for the pairing URL (task 194). Encodes `{base_url}/v1/pair?code={code}`
/// so a phone camera opens the pairing page directly. Rendered on a transparent
/// background; the UI displays it on a white card.
pub fn pairing_qr_svg(base_url: &str, code: &str) -> Result<String, String> {
    let content = format!("{base_url}/v1/pair?code={code}");
    let qr = qrcode::QrCode::new(content.as_bytes()).map_err(|e| format!("qr encode failed: {e}"))?;
    Ok(qr.render::<qrcode::render::svg::Color>().build())
}

// --- Blog publishing: the saved Taskitty vault record is the only credential source ---

/// A blog post request never carries credentials: the record the Blog Posts
/// studio saved in the OS vault is the only source, so an agent can publish
/// without handling (or leaking) an application password. `dry_run` validates
/// the endpoint, the vault record and the payload without contacting the server.
#[derive(Deserialize)]
struct BlogPostRequest {
    title: String,
    content: String,
    image: Option<String>,
    date: Option<String>,
    status: Option<String>,
    dry_run: Option<bool>,
}

#[derive(Deserialize)]
struct BlogEndpointRequest { endpoint: String }

/// The endpoint the Blog Posts studio last connected to; empty when never saved.
/// Every blog handler resolves the vault record by this key, exactly like the
/// WebView does, so "saved in Taskitty" is also what the CLI and MCP see.
fn saved_blog_endpoint() -> String { blog_credentials::load_saved_endpoint() }

/// Explain a rejected remote call the way the Blog Posts studio does: the
/// server's `error`/`message`, plus Sequelize's `details` when it provides them.
fn blog_failure_detail(body: Value) -> String {
    let summary = body.get("error").or_else(|| body.get("message")).and_then(|value| value.as_str()).unwrap_or("The server did not provide an error message");
    let details = body.get("details").and_then(|value| value.as_array()).map(|items| {
        items.iter().filter_map(|item| {
            let path = item.get("path").and_then(|value| value.as_str())?;
            let message = item.get("message").and_then(|value| value.as_str()).unwrap_or("is invalid");
            Some(format!("{path}: {message}"))
        }).collect::<Vec<_>>().join("; ")
    });
    match details {
        Some(detail) if !detail.is_empty() => format!("{summary} ({detail})"),
        _ => summary.to_string(),
    }
}

/// Parse a post listing defensively: a bare array or an object wrapping it
/// under `posts`/`data`, mirroring what the Blog Posts studio accepts.
fn normalize_blog_posts(body: Value) -> Vec<Value> {
    let items: Vec<Value> = match body {
        Value::Array(items) => items,
        Value::Object(_) => body.get("posts").or_else(|| body.get("data")).and_then(|value| value.as_array().map(|items| items.to_vec())).unwrap_or(Vec::new()),
        _ => Vec::new()
    };
    items.iter().map(|item| json!({
        "title": item.get("title").and_then(|value| value.as_str()).unwrap_or_default(),
        "slug": item.get("slug").and_then(|value| value.as_str()).unwrap_or_default(),
        "status": item.get("status").and_then(|value| value.as_str()).unwrap_or_default(),
        "date": item.get("date").and_then(|value| value.as_str()).unwrap_or_default(),
    })).collect()
}

/// Where the Blog Posts studio points and whether the vault already holds a
/// record for it. The application password is never part of this payload.
async fn blog_status(headers: HeaderMap, State(state): State<ApiState>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let endpoint = saved_blog_endpoint();
    if endpoint.is_empty() {
        return Ok(Json(json!({"endpoint": "", "hasSavedEndpoint": false, "message": "no blog endpoint has been saved yet"})));
    }
    match blog_credentials::credential_status(&endpoint) {
        Ok(status) => Ok(Json(json!({"endpoint": endpoint, "hasSavedEndpoint": true, "username": status.username.unwrap_or_default(), "hasApplicationPassword": status.has_application_password, "rememberMode": status.remember_mode}))),
        Err(error) => Err(ApiError::bad(error))
    }
}

/// The vault record for the saved endpoint. This is the only route that hands
/// out the application password, and it stays on the loopback listener.
async fn blog_credentials_load(headers: HeaderMap, State(state): State<ApiState>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let endpoint = saved_blog_endpoint();
    if endpoint.is_empty() { return Err(ApiError::bad("no blog endpoint has been saved; save the connection in the Blog Posts studio first")); }
    match blog_credentials::saved_credentials(&endpoint) {
        Ok(Some(record)) => Ok(Json(json!({"endpoint": endpoint, "username": record.username, "applicationPassword": record.application_password.unwrap_or_default()}))),
        Ok(None) => Err(ApiError::not_found("no saved blog credentials for the saved endpoint")),
        Err(error) => Err(ApiError::bad(error))
    }
}

/// Point the studio at a different endpoint. The vault keeps one record per
/// endpoint, so switching never loses credentials saved for another one.
async fn blog_save_endpoint(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<BlogEndpointRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    Ok(Json(json!({"endpoint": blog_credentials::save_saved_endpoint(req.endpoint).map_err(ApiError::bad)?})))
}

/// Publish using the credentials Taskitty already saved. `dry_run` reports what
/// would be sent without contacting the server, so an agent can verify its
/// setup before uploading anything.
async fn blog_publish_post(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<BlogPostRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let endpoint = saved_blog_endpoint();
    if endpoint.is_empty() { return Err(ApiError::bad("no blog endpoint has been saved; save the connection in the Blog Posts studio first")); }
    if req.title.trim().is_empty() { return Err(ApiError::bad("title is required")); }
    if req.content.trim().is_empty() { return Err(ApiError::bad("content is required")); }
    let status_defaulted = req.status.unwrap_or_else(|| "public".into());
    let status = status_defaulted.trim();
    if !matches!(status, "public" | "draft" | "private") { return Err(ApiError::bad("status must be public, draft or private")); }
    let record = match blog_credentials::saved_credentials(&endpoint) {
        Ok(Some(record)) => record,
        Ok(None) => return Err(ApiError::not_found("no saved blog credentials for the saved endpoint; save them in the Blog Posts studio first")),
        Err(error) => return Err(ApiError::bad(error))
    };
    let date = match req.date {
        Some(value) if !value.trim().is_empty() => value.trim().to_string(),
        _ => crate::db::now_utc()
    };
    if req.dry_run.unwrap_or(false) {
        return Ok(Json(json!({"dryRun": true, "endpoint": endpoint, "username": record.username, "hasApplicationPassword": record.application_password.is_some(), "title": req.title.trim(), "status": status, "date": date})));
    }
    let payload = json!({"title": req.title.trim(), "content": req.content, "image": req.image.unwrap_or_default().trim(), "date": date, "status": status});
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_millis(30_000)).build().map_err(|error| ApiError::bad(format!("could not prepare the blog request: {error}")))?;
    let response = client.post(&endpoint).basic_auth(record.username, Some(record.application_password.unwrap_or_default())).json(&payload).send().await.map_err(|error| ApiError::bad(format!("blog request failed: {error}")))?;
    let http_status = response.status().as_u16();
    let ok = response.status().is_success();
    let text = response.text().await.unwrap_or_default();
    let body: Value = serde_json::from_str(&text).ok().unwrap_or(Value::Null);
    if !ok { let detail = blog_failure_detail(body); return Err(ApiError::bad(format!("Publishing failed ({http_status}): {detail}"))); }
    // A server that stores a different status than requested did not honour the
    // post contract; report that rather than claiming publication succeeded.
    let stored_status = body.get("status").and_then(|value| value.as_str()).unwrap_or(status);
    if stored_status != status { return Err(ApiError::bad(format!("The server saved this as {stored_status}, not the requested {status}. Check the deployed URageNet post route."))); }
    Ok(Json(json!({"slug": body.get("slug").and_then(|value| value.as_str()).unwrap_or_default(), "status": stored_status, "endpoint": endpoint})))
}

/// The posts already on the saved endpoint, parsed the same defensive way the
/// Blog Posts studio uses. Credentials come from the vault, never the caller.
async fn blog_list_posts(headers: HeaderMap, State(state): State<ApiState>) -> Result<Json<Vec<Value>>, ApiError> {
    authorize(&headers, &state)?;
    let endpoint = saved_blog_endpoint();
    if endpoint.is_empty() { return Err(ApiError::bad("no blog endpoint has been saved; save the connection in the Blog Posts studio first")); }
    let record = match blog_credentials::saved_credentials(&endpoint) {
        Ok(Some(record)) => record,
        Ok(None) => return Err(ApiError::not_found("no saved blog credentials for the saved endpoint")),
        Err(error) => return Err(ApiError::bad(error))
    };
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_millis(30_000)).build().map_err(|error| ApiError::bad(format!("could not prepare the blog request: {error}")))?;
    let response = client.get(&endpoint).basic_auth(record.username, Some(record.application_password.unwrap_or_default())).send().await.map_err(|error| ApiError::bad(format!("blog request failed: {error}")))?;
    let http_status = response.status().as_u16();
    let ok = response.status().is_success();
    let text = response.text().await.unwrap_or_default();
    let body: Value = serde_json::from_str(&text).ok().unwrap_or(Value::Null);
    if !ok { let detail = blog_failure_detail(body); return Err(ApiError::bad(format!("Fetching posts failed ({http_status}): {detail}"))); }
    Ok(Json(normalize_blog_posts(body)))
}

/// Blog publishing stays on the loopback listener only: these routes read the
/// OS-vault record, so a LAN companion token must never load or use a blog
/// application password.
fn blog_router() -> Router<ApiState> {
    Router::new()
        .route("/v1/blog/status", get(blog_status))
        .route("/v1/blog/credentials", get(blog_credentials_load))
        .route("/v1/blog/endpoint", post(blog_save_endpoint))
        .route("/v1/blog/posts", post(blog_publish_post))
        .route("/v1/blog/posts/list", get(blog_list_posts))
}

/// The shared task endpoints used by both listeners (loopback and companion).
fn task_router() -> Router<ApiState> {
    Router::new()
        .route("/v1/automation/worker", get(worker_get).post(worker_save))
        .route("/v1/automation/worker/run", post(worker_run))
        .route("/v1/health", get(health))
        .route("/v1/workspaces", post(workspaces))
        .route("/v1/project-config", post(write_project_config))
        .route("/v1/workspace-groups", post(workspace_groups))
        .route("/v1/workspace-groups/create", post(create_workspace_group_api))
        .route("/v1/workspace-groups/{id}/style", post(set_workspace_group_style_api))
        .route("/v1/workspaces/create", post(create_workspace_api))
        .route("/v1/workspaces/assign-group", post(assign_workspace_group))
        .route("/v1/boards", post(boards))
        .route("/v1/boards/{id}", post(board).patch(edit_board).delete(delete_board))
        .route("/v1/boards/create", post(create_board))
        .route("/v1/lists", post(create_list))
        .route("/v1/lists/{id}", patch(edit_list).delete(delete_list))
        .route("/v1/lists/{id}/tasks", post(list_tasks))
        .route("/v1/tasks", post(create_task))
        .route("/v1/tasks/{id}", post(task_detail).patch(edit_task).delete(delete_task))
        .route("/v1/tasks/{id}/comments", post(create_comment))
        .route("/v1/tasks/{id}/links", post(task_links_api))
        .route("/v1/tasks/{id}/mentions", post(task_mentions_api))
        .route("/v1/links", post(add_link_api))
        .route("/v1/links/{id}", axum::routing::delete(remove_link_api))
        .route("/v1/graph", post(graph_api))
        .route("/v1/tasks/{id}/reflections", post(save_reflections))
        .route("/v1/tasks/{id}/attachments", post(attach_task))
        .route("/v1/tasks/{id}/move", post(move_task_api))
        .route("/v1/release", post(release_tasks))
        .route("/v1/workspace/version", post(workspace_version_api))
        .route("/v1/agent-context", post(agent_context_api))
        .route("/v1/agent-context/update", post(agent_context_update_api))
        .route("/v1/lists/{id}/move", post(move_list_api))
        .route("/v1/boards/{id}/move", post(move_board_api))
        .route("/v1/comments/{id}", patch(edit_comment).delete(delete_comment))
        .route("/v1/comments/{id}/attachments", post(attach_comment))
        .route("/v1/media", post(media_list))
        .route("/v1/media/upload", post(media_upload))
        .route("/v1/media/{id}", post(media_get).delete(media_delete))
        .route("/v1/boards/{id}/tags", post(tags))
        .route("/v1/tags", post(create_tag))
        .route("/v1/tags/{id}", patch(edit_tag).delete(delete_tag))
        .route("/v1/tasks/{id}/tags", post(add_task_tag))
        .route("/v1/tasks/{id}/tags/{tag_id}", axum::routing::delete(remove_task_tag))
        .route("/v1/tasks/{id}/checklists", post(create_checklist))
        .route("/v1/checklists/{id}", patch(rename_checklist_api).delete(delete_checklist))
        .route("/v1/checklists/{id}/todos", post(create_todo))
        .route("/v1/todos/{id}", patch(edit_todo).delete(delete_todo))
        .route("/v1/milestones", post(milestones_list))
        .route("/v1/milestones/create", post(create_milestone))
        .route("/v1/milestones/{id}", patch(edit_milestone).delete(delete_milestone))
        .route("/v1/milestone-categories", post(create_milestone_category))
        .route("/v1/milestone-categories/{id}", patch(edit_milestone_category).delete(delete_milestone_category))
        .route("/v1/tasks/{id}/milestones", post(add_task_milestone))
        .route("/v1/tasks/{id}/milestones/{milestone_id}", axum::routing::delete(remove_task_milestone))
        .route("/v1/members", post(members))
        .route("/v1/members/create", post(create_member))
        .route("/v1/tasks/{id}/members", post(add_task_member))
        .route("/v1/tasks/{id}/members/{member_id}", axum::routing::delete(remove_task_member))
        .route("/v1/boards/{id}/members", post(add_board_member))
        .route("/v1/boards/{id}/members/{member_id}", axum::routing::delete(remove_board_member))
        .route("/v1/export/markdown", post(export_markdown))
        .route("/v1/export/markdown/save", post(export_markdown_save))
        .route("/v1/report/text", post(report_text))
        .route("/v1/notes/create", post(create_note_api))
        .route("/v1/mindmap", post(canvas::mindmap_list))
        .route("/v1/mindmap/thoughts", post(canvas::mindmap_add))
        .route("/v1/mindmap/thoughts/{id}", patch(canvas::mindmap_update).delete(canvas::mindmap_remove))
        .route("/v1/mindmap/tidy", post(canvas::mindmap_tidy))
        .route("/v1/flowchart", post(canvas::flowchart_get))
        .route("/v1/flowchart/save", post(canvas::flowchart_save))
        .route("/v1/changes", post(changes))
}

/// The loopback automation API (always bound to 127.0.0.1). Accepts the desktop
/// master token and paired-device tokens alike — it never leaves this machine.
fn build_loopback_router(state: ApiState) -> Router {
    task_router()
        .merge(blog_router())
        .layer(axum::middleware::from_fn_with_state(state.clone(), offline_sync_middleware))
        .with_state(state)
}

/// The opt-in LAN companion listener deliberately exposes only the Android
/// companion's workspace/board/task sync surface. Administrative, filesystem,
/// reporting, media, cross-workspace and automation-worker routes stay on the
/// loopback API even when a paired device has a valid device token.
fn build_companion_router(state: ApiState) -> Router {
    Router::new()
        .route("/v1/health", get(health))
        .route("/v1/workspaces", post(workspaces))
        .route("/v1/workspace-groups", post(workspace_groups))
        .route("/v1/boards", post(boards))
        .route("/v1/boards/{id}", post(board).patch(edit_board))
        .route("/v1/lists/{id}/tasks", post(list_tasks))
        .route("/v1/tasks", post(create_task))
        .route("/v1/tasks/{id}", post(task_detail).patch(edit_task).delete(delete_task))
        // Paired devices may attach a bounded file to an existing task. The
        // handler reuses the same authorization, registered-workspace and
        // 20 MiB decoded-byte checks as the loopback API.
        .route("/v1/tasks/{id}/attachments", post(attach_task))
        .route("/v1/tasks/{id}/comments", post(create_comment))
        .route("/v1/comments/{id}", patch(edit_comment).delete(delete_comment))
        .route("/v1/tasks/{id}/move", post(move_task_api))
        .route("/v1/changes", post(changes))
        .route("/v1/pair", get(pair_get).post(pair_post))
        .layer(axum::middleware::from_fn_with_state(state.clone(), offline_sync_middleware))
        .with_state(state)
}

/// Starts the loopback server. The desktop application is intentionally not
/// required: use the companion binary as a background process when automating.
pub async fn serve(port: u16) -> Result<(), String> {
    let config = load_companion_config();
    if !config.enabled {
        return serve_with_companion(port, None).await;
    }
    let companion = match config.tls() {
        Ok(tls) => Some(CompanionEndpoint { bind_address: config.bind_address, port: config.port, tls }),
        Err(error) => {
            // Keep the desktop's loopback API usable, but never reinterpret a
            // broken TLS request as permission to open a plaintext LAN port.
            eprintln!("companion listener disabled: invalid TLS configuration: {error}");
            None
        }
    };
    serve_with_companion(port, companion).await
}

/// Bind address + port of the opt-in companion listener. `tls` selects the
/// self-signed-TLS transport (task 194). Configured TLS is fail-closed: unreadable
/// or invalid material prevents the companion listener from starting.
#[derive(Debug, Clone)]
pub struct CompanionEndpoint { pub bind_address: String, pub port: u16, pub tls: Option<CompanionTls> }

fn shared_api_stores() -> (Arc<CompanionStore>, Arc<MutationStore>, Arc<RevisionLog>) {
    (
        Arc::new(CompanionStore::new(CompanionStore::default_path())),
        Arc::new(MutationStore::new(MutationStore::default_path())),
        Arc::new(RevisionLog::new(RevisionLog::default_path())),
    )
}

/// Starts the loopback API on `port` and, when `companion` is `Some`, a second
/// LAN listener for paired Android devices (task 194). The loopback listener
/// always binds to 127.0.0.1; the companion listener only exists after explicit
/// opt-in, so the default deployment never exposes anything beyond this machine.
pub async fn serve_with_companion(port: u16, companion: Option<CompanionEndpoint>) -> Result<(), String> {
    tokio::spawn(automation_worker::scheduler());
    tokio::spawn(crate::task_scripts::scheduler());
    install_crypto_provider();
    let token = Arc::new(token().map_err(|e| e.1)?);
    let (devices, mutations, revisions) = shared_api_stores();

    // The opt-in companion listener runs as its own task so a bind failure here can
    // never take down the loopback API. Only paired-device tokens are accepted
    // on it — the desktop master token is rejected by `authorize`. When TLS is
    // configured, every connection is upgraded through rustls before axum sees it.
    if let Some(endpoint) = companion {
        let state = ApiState { token: token.clone(), devices: devices.clone(), mutations: mutations.clone(), revisions: revisions.clone(), companion_only: true, secure_transport: false };
        let addr = format!("{}:{}", endpoint.bind_address, endpoint.port);
        tokio::spawn(async move {
            match spawn_companion_listener(&addr, endpoint.tls.as_ref()).await {
                Ok(CompanionListener::Plain(listener)) => {
                    let app = build_companion_router(state.clone());
                    eprintln!("Taskitty companion endpoint listening at http://{addr} (paired devices only; the desktop token is not accepted here)");
                    if let Err(e) = axum::serve(listener, app).await {
                        eprintln!("companion endpoint error: {e}");
                    }
                }
                Ok(CompanionListener::Tls(listener)) => {
                    let app = build_companion_router(ApiState { secure_transport: true, ..state });
                    eprintln!("Taskitty companion endpoint listening at https://{addr} (self-signed TLS; paired devices only)");
                    if let Err(e) = axum::serve(listener, app).await {
                        eprintln!("companion endpoint error: {e}");
                    }
                }
                Err(e) => eprintln!("could not start the Taskitty companion endpoint at {addr}: {e} (loopback API keeps running)"),
            }
        });
    }

    let listener = tokio::net::TcpListener::bind(format!("127.0.0.1:{port}"))
        .await
        .map_err(|e| format!("failed to bind 127.0.0.1:{port}: {e}"))?;
    eprintln!("Taskitty local API listening at http://127.0.0.1:{port}");
    axum::serve(listener, build_loopback_router(ApiState { token, devices, mutations, revisions, companion_only: false, secure_transport: true }))
        .await
        .map_err(|e| format!("API server error: {e}"))
}

/// The bound companion endpoint socket (task 194): plain TCP for LAN mode or a
/// rustls-upgraded listener for TLS mode.
enum CompanionListener { Plain(tokio::net::TcpListener), Tls(TlsListener) }

/// Binds the companion endpoint at `addr`. When TLS material is configured it
/// loads the PEM cert/key and wraps the socket in a rustls acceptor. Invalid
/// material is an error, never an instruction to downgrade to plain TCP.
async fn spawn_companion_listener(addr: &str, tls: Option<&CompanionTls>) -> Result<CompanionListener, String> {
    let inner = tokio::net::TcpListener::bind(addr).await.map_err(|error| error.to_string())?;
    match tls {
        Some(material) => {
            let config = load_companion_server_config(&material.cert_path, &material.key_path)?;
            Ok(CompanionListener::Tls(TlsListener { inner, acceptor: tokio_rustls::server::TlsAcceptor::from(Arc::new(config)) }))
        }
        None => Ok(CompanionListener::Plain(inner)),
    }
}

/// A TCP listener that upgrades every accepted connection through a rustls
/// handshake before handing it to axum (task 194). Handshake failures are logged
/// and the loop continues, matching axum's own accept-error contract.
struct TlsListener {
    inner: tokio::net::TcpListener,
    acceptor: tokio_rustls::server::TlsAcceptor,
}

impl axum::serve::Listener for TlsListener {
    type Io = tokio_rustls::server::TlsStream<tokio::net::TcpStream>;
    type Addr = std::net::SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            let (stream, addr) = match self.inner.accept().await {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("companion listener accept error: {e}");
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                    continue;
                }
            };
            match self.acceptor.accept(stream).await {
                Ok(tls) => return (tls, addr),
                Err(e) => eprintln!("companion TLS handshake failed from {addr}: {e}"),
            }
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> { self.inner.local_addr() }
}

pub fn default_port() -> u16 { std::env::var("TASKITTY_API_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_PORT) }
pub fn print_token() -> Result<(), String> { println!("{}", token().map_err(|e| e.1)?); Ok(()) }

/// Returns the persisted bearer token, generating one on first use. The desktop
/// app surfaces it in its settings overlay so released users can copy it without
/// touching files or terminals. Never log or commit it.
pub fn managed_token() -> Result<String, String> { token().map_err(|e| e.1) }

// ---------------------------------------------------------------------------
// Tests (task 194: companion pairing + offline sync)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;

    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn temp_dir() -> PathBuf {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("taskitty-api-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn store_in(dir: &std::path::Path) -> CompanionStore { CompanionStore::new(dir.join("api-companion-devices.json")) }

    /// Serializes the tests that mutate the process-global `TASKITTY_DATA_DIR` so
    /// parallel test threads never observe each other's data dir.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    struct EnvGuard { _lock: std::sync::MutexGuard<'static, ()> }
    impl Drop for EnvGuard {
        fn drop(&mut self) { std::env::remove_var("TASKITTY_DATA_DIR"); }
    }

    /// Points `workspace::data_dir()` at `dir` until the guard is dropped.
    fn with_data_dir(dir: &PathBuf) -> EnvGuard {
        let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("TASKITTY_DATA_DIR", dir);
        EnvGuard { _lock: lock }
    }

    /// An ephemeral free port (bind to :0, read it back, release).
    async fn free_port() -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        port
    }

    #[test]
    fn random_hex_is_lowercase_hex_of_requested_length() {
        let a = random_hex(4).unwrap();
        assert_eq!(a.len(), 8);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_ne!(a, random_hex(4).unwrap()); // 32 bits of entropy: collisions are negligible
    }

    #[test]
    fn random_hex_refuses_entropy_failure() {
        let error = random_hex_with(4, |_| Err("CSPRNG unavailable".into())).unwrap_err();
        assert_eq!(error, "CSPRNG unavailable");
    }

    #[test]
    fn ct_eq_matches_and_differs() {
        assert!(ct_eq("abcd", "abcd"));
        assert!(!ct_eq("abcd", "abce"));
        assert!(!ct_eq("abcd", "abcde")); // different lengths never match
    }

    #[test]
    fn companion_config_defaults_to_disabled_with_serde_fills() {
        let default = CompanionConfig::default();
        assert!(!default.enabled); // loopback-only until the user opts in
        assert_eq!(default.bind_address, "0.0.0.0");

        // A partial file (e.g. only `enabled`) still gets the documented defaults.
        let parsed: CompanionConfig = serde_json::from_str(r#"{"enabled": true}"#).unwrap();
        assert!(parsed.enabled);
        assert_eq!(parsed.bind_address, "0.0.0.0");
        assert_eq!(parsed.port, 38_474);
    }

    #[test]
    fn pairing_code_is_single_use_and_case_insensitive() {
        let store = store_in(&temp_dir());
        let display = store.rotate_pairing_code().unwrap();
        // Display form is XXXX-XXXX; the stored raw code is lowercase hex.
        assert_eq!(display.len(), 9);
        assert_eq!(&display[4..5], "-");
        let raw = store.active_pairing_code().unwrap().unwrap();
        assert_eq!(raw, display.replace('-', ""));

        // The phone may present the code in any case (the desktop UI shows it uppercased).
        let device = store.pair_device(&display.to_uppercase(), "Pixel 9").unwrap();
        assert_eq!(device.name, "Pixel 9");
        assert_eq!(device.token.len(), 64);

        // Consumed: the same code no longer works and nothing is on offer.
        assert!(store.pair_device(&display, "second phone").is_err());
        assert_eq!(store.active_pairing_code().unwrap(), None);
    }

    #[test]
    fn pairing_rejects_wrong_codes_without_consuming() {
        let store = store_in(&temp_dir());
        // No code on offer at all.
        assert!(store.pair_device("abcd1234", "ghost").is_err());

        let display = store.rotate_pairing_code().unwrap();
        // A wrong attempt must not burn the real code.
        assert!(store.pair_device(&format!("{}-ffff", &display[..4]), "wrong").is_err());
        let device = store.pair_device(&display, "real phone").unwrap();
        assert_eq!(device.name, "real phone");
    }

    #[test]
    fn pairing_code_expires_and_locks_after_bounded_wrong_attempts() {
        let store = store_in(&temp_dir());
        let expired = store.rotate_pairing_code().unwrap();
        let mut file = store.load().unwrap();
        file.pairing.as_mut().unwrap().expires_at_ms = now_ms() - 1;
        store.save(&file).unwrap();
        assert!(store.pair_device(&expired, "late phone").is_err());
        assert_eq!(store.active_pairing_code().unwrap(), None);

        let valid = store.rotate_pairing_code().unwrap();
        for _ in 0..MAX_PAIRING_ATTEMPTS {
            assert!(store.pair_device("0000-0000", "attacker").is_err());
        }
        assert_eq!(store.active_pairing_code().unwrap(), None);
        assert!(store.pair_device(&valid, "real phone").is_err());
    }

    #[test]
    fn partial_tls_configuration_is_rejected() {
        let config = CompanionConfig {
            enabled: true,
            tls_cert_path: Some("missing-cert.pem".into()),
            ..Default::default()
        };
        assert!(config.tls().is_err());
        assert_eq!(config.mode(), "tls");
    }

    #[tokio::test]
    async fn companion_router_omits_admin_and_filesystem_routes() {
        let dir = temp_dir();
        let state = ApiState {
            token: Arc::new("desktop-token".into()),
            devices: Arc::new(store_in(&dir)),
            mutations: Arc::new(MutationStore::new(dir.join("mutations.json"))),
            revisions: Arc::new(RevisionLog::new(dir.join("revisions.json"))),
            companion_only: true,
            secure_transport: true,
        };
        let app = build_companion_router(state);
        for path in ["/v1/export/markdown/save", "/v1/project-config", "/v1/automation/worker/run"] {
            let response = app.clone().oneshot(
                Request::builder().method("POST").uri(path).body(Body::empty()).unwrap(),
            ).await.unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path} must stay loopback-only");
        }
    }

    #[test]
    fn export_save_stays_inside_registered_project_root() {
        let dir = temp_dir();
        let _env = with_data_dir(&dir);
        let workspace_path = dir.join("source.sqlite").to_string_lossy().into_owned();
        let project = dir.join("project");
        let allowed = project.join("memory-bank").join("exports").join("nested");
        let outside = dir.join("outside");
        std::fs::create_dir_all(&allowed).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let mut registry = workspace::Registry { workspaces: vec![workspace_path.clone()], ..Default::default() };
        registry.project_dirs.insert(workspace_path.clone(), project.to_string_lossy().into_owned());
        registry.save(&workspace::registry_file()).unwrap();

        let default_root = safe_export_output_dir(Some(&workspace_path), None).unwrap();
        assert!(default_root.ends_with("memory-bank\\exports") || default_root.ends_with("memory-bank/exports"));
        assert_eq!(safe_export_output_dir(Some(&workspace_path), Some(&allowed.to_string_lossy())).unwrap(), std::fs::canonicalize(&allowed).unwrap());
        assert!(safe_export_output_dir(Some(&workspace_path), Some(&outside.to_string_lossy())).is_err());
    }

    #[test]
    fn pairing_cancel_stops_the_code_immediately() {
        let store = store_in(&temp_dir());
        let display = store.rotate_pairing_code().unwrap();
        store.clear_pairing_code().unwrap();
        assert_eq!(store.active_pairing_code().unwrap(), None);
        assert!(store.pair_device(&display, "late phone").is_err());
    }

    #[test]
    fn device_tokens_authorize_refresh_and_revoke() {
        let store = store_in(&temp_dir());
        let first = store.rotate_pairing_code().unwrap();
        let a = store.pair_device(&first, "phone A").unwrap();
        let second = store.rotate_pairing_code().unwrap();
        let b = store.pair_device(&second, "phone B").unwrap();

        assert!(store.authorize_token(&a.token)); // a hit also refreshes last_seen_at
        assert!(!store.authorize_token("not-a-token"));
        let devices = store.list_devices().unwrap();
        assert_eq!(devices.len(), 2);
        assert!(devices[0].last_seen_at.is_some());

        assert!(store.revoke_device(&a.id).unwrap()); // revocation kills the token
        assert!(!store.authorize_token(&a.token));
        assert!(store.authorize_token(&b.token)); // sibling device is unaffected
        assert!(!store.revoke_device("unknown-id").unwrap());
    }

    #[test]
    fn mutation_journal_is_scoped_per_workspace_and_bounded() {
        let dir = temp_dir();
        let store = MutationStore::new(dir.join("api-mutations.json"));

        // Seed near the cap so trimming is exercised without 500 round-trips.
        let seed: Vec<MutationEntry> = (0..MAX_MUTATION_ENTRIES - 2)
            .map(|i| MutationEntry { id: format!("seed-{i}"), workspace: "ws-a".into(), response: json!({ "id": i }), at: "t".into() })
            .collect();
        std::fs::write(&store.path, serde_json::to_string(&seed).unwrap()).unwrap();

        store.record(MutationEntry { id: "m1".into(), workspace: "ws-a".into(), response: json!({ "id": 1 }), at: "t".into() });
        // The same mutation id in a different workspace is a distinct journal line.
        store.record(MutationEntry { id: "m1".into(), workspace: "ws-b".into(), response: json!({ "other": true }), at: "t".into() });
        store.record(MutationEntry { id: "m2".into(), workspace: "ws-a".into(), response: json!({ "id": 2 }), at: "t".into() });

        assert_eq!(store.lookup("ws-a", "m1"), Some(json!({ "id": 1 })));
        assert_eq!(store.lookup("ws-b", "m1"), Some(json!({ "other": true })));
        assert_eq!(store.lookup("ws-a", "unseen"), None);

        // Oldest entries are trimmed once the cap is exceeded.
        let entries = store.load();
        assert_eq!(entries.len(), MAX_MUTATION_ENTRIES);
        assert_eq!(entries.first().unwrap().id, "seed-1");
    }

    #[test]
    fn revision_log_bumps_and_feeds_changes_since() {
        let log = RevisionLog::new(temp_dir().join("api-revisions.json"));
        assert_eq!(log.current("ws"), 0); // never mutated through the API yet

        assert_eq!(log.bump("ws", "POST", "/v1/boards"), 1);
        assert_eq!(log.bump("ws", "PATCH", "/v1/tasks/7"), 2);
        log.bump("other-ws", "POST", "/v1/boards"); // other workspaces keep their own line

        let since_1 = log.since("ws", 1);
        assert_eq!(since_1.iter().map(|c| c.rev).collect::<Vec<_>>(), vec![2]); // exclusive `since`
        assert_eq!(log.since("ws", 0).len(), 2); // oldest first
        assert!(log.since("unknown-ws", 0).is_empty());
    }

    #[test]
    fn authorize_enforces_the_companion_only_boundary() {
        let dir = temp_dir();
        let devices = Arc::new(store_in(&dir));
        let code = devices.rotate_pairing_code().unwrap();
        let device = devices.pair_device(&code, "phone").unwrap();

        let loopback_state = ApiState {
            token: Arc::new("master-token".into()),
            devices: devices.clone(),
            mutations: Arc::new(MutationStore::new(dir.join("api-mutations.json"))),
            revisions: Arc::new(RevisionLog::new(dir.join("api-revisions.json"))),
            companion_only: false,
            secure_transport: true,
        };
        let lan_state = ApiState { token: loopback_state.token.clone(), devices, mutations: loopback_state.mutations.clone(), revisions: loopback_state.revisions.clone(), companion_only: true, secure_transport: false };

        let mut master_headers = HeaderMap::new();
        master_headers.insert(AUTHORIZATION, "Bearer master-token".parse().unwrap());
        assert!(authorize(&master_headers, &loopback_state).is_ok()); // master works on loopback...
        assert!(authorize(&master_headers, &lan_state).is_err()); // ...but never on the LAN listener

        let mut device_headers = HeaderMap::new();
        device_headers.insert(AUTHORIZATION, format!("Bearer {}", device.token).parse().unwrap());
        assert!(authorize(&device_headers, &loopback_state).is_ok()); // device tokens work on both...
        assert!(authorize(&device_headers, &lan_state).is_ok());

        let empty = HeaderMap::new();
        assert!(authorize(&empty, &loopback_state).is_err()); // nothing works without a token
    }

    #[test]
    fn data_dir_env_override_and_workspace_key_canonicalization() {
        // Points the whole data dir at its own temp folder for the duration of the call.
        let dir = temp_dir();
        let _env = with_data_dir(&dir);

        assert_eq!(workspace::data_dir(), dir);

        let mut reg = workspace::Registry { workspaces: vec!["C:\\Temp\\TaskittyWS".into()], active: Some("C:\\Temp\\TaskittyWS".into()), ..Default::default() };
        reg.save(&workspace::registry_file()).unwrap();

        // No explicit workspace → the registry's active entry.
        assert_eq!(resolve_workspace_key(None).unwrap(), "C:\\Temp\\TaskittyWS");
        // Unregistered workspaces are rejected like in `db_for`.
        assert!(resolve_workspace_key(Some("C:\\Nowhere\\else")).is_err());

        if cfg!(target_os = "windows") || cfg!(target_os = "macos") {
            // Case-insensitive file systems: different casings share one revision line.
            assert_eq!(resolve_workspace_key(Some("c:\\temp\\taskittyws")).unwrap(), "C:\\Temp\\TaskittyWS");
        } else {
            assert_eq!(resolve_workspace_key(Some("C:\\Temp\\TaskittyWS")).unwrap(), "C:\\Temp\\TaskittyWS");
        }
    }

    #[test]
    fn companion_config_round_trips_tls_fields_and_stays_backward_compatible() {
        // Old-format files (no tls fields) still load and report LAN mode.
        let legacy: CompanionConfig = serde_json::from_str(r#"{"enabled": true, "bind_address": "0.0.0.0", "port": 38474}"#).unwrap();
        assert_eq!(legacy.mode(), "lan");
        assert!(legacy.tls().unwrap().is_none());

        let mut config = CompanionConfig::default();
        config.enabled = true;
        config.tls_cert_path = Some("cert.pem".into());
        config.tls_key_path = Some("key.pem".into());
        let parsed: CompanionConfig = serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(parsed.mode(), "tls");
        assert_eq!(parsed.tls().unwrap().unwrap().cert_path, "cert.pem");

        // Only one path set is still TLS-requested, but fail-closed.
        let partial: CompanionConfig = serde_json::from_str(r#"{"enabled": true, "tls_cert_path": "cert.pem"}"#).unwrap();
        assert_eq!(partial.mode(), "tls");
        assert!(partial.tls().is_err());
    }

    #[test]
    fn ensure_companion_tls_cert_generates_a_loadable_pair() {
        let dir = temp_dir();
        let _env = with_data_dir(&dir);

        let (cert, key) = ensure_companion_tls_cert().unwrap();
        assert!(cert.is_file());
        assert!(key.is_file());
        assert!(std::fs::read_to_string(&cert).unwrap().contains("BEGIN CERTIFICATE"));
        assert!(std::fs::read_to_string(&key).unwrap().contains("PRIVATE KEY"));

        // The pair must load into the rustls server config the listener serves with.
        let cert_str = cert.to_string_lossy().into_owned();
        let key_str = key.to_string_lossy().into_owned();
        assert!(load_companion_server_config(&cert_str, &key_str).is_ok());

        // Idempotent: a second call keeps the existing pair instead of re-minting.
        let before = std::fs::read_to_string(&cert).unwrap();
        let (cert2, key2) = ensure_companion_tls_cert().unwrap();
        assert_eq!(cert2, cert);
        assert_eq!(key2, key);
        assert_eq!(std::fs::read_to_string(&cert).unwrap(), before);

        // Garbage in the PEM files surfaces as a load error, not a panic.
        std::fs::write(&key, "not a pem").unwrap();
        let err = load_companion_server_config(&cert_str, &key_str).unwrap_err();
        assert!(err.contains("private key"), "{err}");
    }

    #[tokio::test]
    async fn companion_tls_listener_serves_pairing_over_https() {
        // Full round trip: self-signed cert → rustls listener → pairing over TLS.
        let dir = temp_dir();
        let _env = with_data_dir(&dir);

        let (cert, key) = ensure_companion_tls_cert().unwrap();
        let companion_port = free_port().await;
        let loopback_port = free_port().await;
        let endpoint = CompanionEndpoint {
            bind_address: "127.0.0.1".into(),
            port: companion_port,
            tls: Some(CompanionTls { cert_path: cert.to_string_lossy().into_owned(), key_path: key.to_string_lossy().into_owned() }),
        };
        let server = tokio::spawn(async move { serve_with_companion(loopback_port, Some(endpoint)).await });

        // A client that accepts the self-signed cert — what a phone does after trusting it.
        install_crypto_provider();
        let client = reqwest::Client::builder().danger_accept_invalid_certs(true).build().unwrap();
        let base = format!("https://127.0.0.1:{companion_port}");

        // Wait for the listener to come up; any response (even 401) proves TLS works,
        // because /v1/health requires a token on every listener.
        let mut up = false;
        for _ in 0..100 {
            if client.get(format!("{base}/v1/health")).send().await.is_ok() { up = true; break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(up, "companion TLS listener did not come up on port {companion_port}");

        // Pair a device through the TLS endpoint exactly like the Android app would.
        let store = CompanionStore::new(CompanionStore::default_path());
        let code = store.rotate_pairing_code().unwrap();
        let resp = client
            .post(format!("{base}/v1/pair"))
            .json(&json!({ "code": code, "deviceName": "TLS test phone" }))
            .send()
            .await
            .expect("pair request over TLS");
        assert_eq!(resp.status(), 200);
        let body: Value = resp.json().await.unwrap();
        let token = body["token"].as_str().unwrap().to_string();

        // The freshly issued device token is accepted on the same listener.
        let health = client
            .get(format!("{base}/v1/health"))
            .bearer_auth(&token)
            .send()
            .await
            .expect("health request over TLS");
        assert_eq!(health.status(), 200);

        server.abort(); // the loopback listener keeps running until aborted
    }

    /// Full CRUD round trip for tags, checklists/todos and milestones over the loopback API.
    #[tokio::test]
    async fn tag_checklist_todo_milestone_crud_round_trip() {
        let dir = temp_dir();
        let _env = with_data_dir(&dir);

        // A fresh registered workspace; AppDb::open creates its schema on first use.
        let ws = dir.join("ws.sqlite");
        let mut reg = workspace::Registry { workspaces: vec![ws.to_string_lossy().into_owned()], active: Some(ws.to_string_lossy().into_owned()), ..Default::default() };
        reg.save(&workspace::registry_file()).unwrap();

        let port = free_port().await;
        let server = tokio::spawn(async move { serve_with_companion(port, None).await });

        install_crypto_provider();
        let client = reqwest::Client::new();
        let base = format!("http://127.0.0.1:{port}");

        // Wait for the listener; any response (even 401) proves it is up.
        let mut up = false;
        for _ in 0..100 {
            if client.get(format!("{base}/v1/health")).send().await.is_ok() { up = true; break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(up, "loopback API did not come up on port {port}");

        let token = std::fs::read_to_string(workspace::api_token_file()).unwrap().trim().to_string();

        // One authenticated call per (method, path, body); returns status + parsed JSON.
        async fn call(client: &reqwest::Client, token: &str, base: &str, method: reqwest::Method, path: &str, body: Value) -> (u16, Value) {
            let resp = client.request(method, format!("{base}{path}"))
                .bearer_auth(token).json(&body).send().await.unwrap();
            let status = resp.status().as_u16();
            let value: Value = resp.json().await.unwrap_or(Value::Null);
            (status, value)
        }

        // Seed: board → list → card.
        let (_, b) = call(&client, &token, &base, reqwest::Method::POST, "/v1/boards/create", json!({ "name": "API CRUD" })).await;
        let board_id = b["id"].as_i64().unwrap();
        let (_, l) = call(&client, &token, &base, reqwest::Method::POST, "/v1/lists", json!({ "board_id": board_id, "name": "Doing" })).await;
        let list_id = l["id"].as_i64().unwrap();
        let (_, t) = call(&client, &token, &base, reqwest::Method::POST, "/v1/tasks", json!({ "list_id": list_id, "name": "Card" })).await;
        let task_id = t["id"].as_i64().unwrap();
        // The create response reports the server-stamped `added_datetime` (the request has
        // no field for it), so callers/LLMs see the creation time without a follow-up read.
        let added = t["added_datetime"].as_str().unwrap();
        assert!(added.len() == "2026-01-02T03:04:05.678Z".len() && added.ends_with("Z"));
        assert_eq!(t["edited_datetime"], t["added_datetime"]);
        assert_eq!(t["last_activity_datetime"], t["added_datetime"]);

        // --- Tags: create → edit (rename + recolor) → link to card → delete.
        let (_, tag) = call(&client, &token, &base, reqwest::Method::POST, "/v1/tags", json!({ "board_id": board_id, "name": "alpha", "color": "#ff0000" })).await;
        let tag_id = tag["id"].as_i64().unwrap();

        let (s, _) = call(&client, &token, &base, reqwest::Method::PATCH, &format!("/v1/tags/{tag_id}"), json!({ "name": "beta", "color": "#00ff00" })).await;
        assert_eq!(s, 200);

        let (_, tags) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/boards/{board_id}/tags"), json!({})).await;
        assert_eq!(tags[0]["name"], "beta");
        assert_eq!(tags[0]["color"], "#00ff00");

        let (s, _) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/tasks/{task_id}/tags"), json!({ "tag_id": tag_id })).await;
        assert_eq!(s, 200); // the card now carries the tag

        let (s, _) = call(&client, &token, &base, reqwest::Method::DELETE, &format!("/v1/tags/{tag_id}"), json!({})).await;
        assert_eq!(s, 200);
        let (_, tags) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/boards/{board_id}/tags"), json!({})).await;
        assert!(tags.as_array().unwrap().is_empty()); // tag gone and its card link cascaded

        let (s, _) = call(&client, &token, &base, reqwest::Method::PATCH, "/v1/tags/999999", json!({ "name": "ghost" })).await;
        assert_eq!(s, 404);
        let (s, _) = call(&client, &token, &base, reqwest::Method::DELETE, "/v1/tags/999999", json!({})).await;
        assert_eq!(s, 404);

        // --- Checklists + todos: create → rename → add todos → toggle/edit → delete.
        let (_, cl) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/tasks/{task_id}/checklists"), json!({ "name": "Steps" })).await;
        let checklist_id = cl["id"].as_i64().unwrap();

        let (s, _) = call(&client, &token, &base, reqwest::Method::PATCH, &format!("/v1/checklists/{checklist_id}"), json!({ "name": "Renamed steps" })).await;
        assert_eq!(s, 200);

        let (_, todo_a) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/checklists/{checklist_id}/todos"), json!({ "name": "first" })).await;
        let todo_a = todo_a["id"].as_i64().unwrap();
        let (_, todo_b) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/checklists/{checklist_id}/todos"), json!({ "name": "second" })).await;
        let todo_b = todo_b["id"].as_i64().unwrap();

        // Toggle done on one, rename the other.
        let (s, body) = call(&client, &token, &base, reqwest::Method::PATCH, &format!("/v1/todos/{todo_a}"), json!({ "done": true })).await;
        assert_eq!(s, 200);
        assert_eq!(body["done"], true);

        let (s, _) = call(&client, &token, &base, reqwest::Method::PATCH, &format!("/v1/todos/{todo_b}"), json!({ "name": "second (edited)" })).await;
        assert_eq!(s, 200);

        // The card detail reflects the rename and the done state (nested under "task").
        let (_, task) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/tasks/{task_id}"), json!({})).await;
        assert_eq!(task["task"]["checklists"][0]["name"], "Renamed steps");
        let todos = &task["task"]["checklists"][0]["todos"];
        assert_eq!(todos[0]["done"], true);
        assert_eq!(todos[1]["name"], "second (edited)");

        // Delete one todo, then the whole checklist.
        let (s, _) = call(&client, &token, &base, reqwest::Method::DELETE, &format!("/v1/todos/{todo_b}"), json!({})).await;
        assert_eq!(s, 200);
        let (_, task) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/tasks/{task_id}"), json!({})).await;
        assert_eq!(task["task"]["checklists"][0]["todos"].as_array().unwrap().len(), 1);

        let (s, _) = call(&client, &token, &base, reqwest::Method::DELETE, &format!("/v1/checklists/{checklist_id}"), json!({})).await;
        assert_eq!(s, 200);
        let (_, task) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/tasks/{task_id}"), json!({})).await;
        assert!(task["task"]["checklists"].as_array().unwrap().is_empty());

        // --- Workflow flags: marking done stamps `done_datetime` server-side (the request
        // has no field for it) and the PATCH response echoes it, so callers/LLMs see the
        // completion time without a follow-up detail read.
        let (s, body) = call(&client, &token, &base, reqwest::Method::PATCH, &format!("/v1/tasks/{task_id}"), json!({ "done": true })).await;
        assert_eq!(s, 200);
        assert_eq!(body["id"].as_i64().unwrap(), task_id);
        let done = body["done_datetime"].as_str().unwrap();
        assert!(done.len() == "2026-01-02T03:04:05.678Z".len() && done.ends_with("Z"));
        assert!(done >= added); // stamped now, i.e. at or after the creation stamp
        let (_, task) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/tasks/{task_id}"), json!({})).await;
        assert_eq!(task["task"]["done_datetime"], body["done_datetime"]); // the stored row agrees
        assert_eq!(task["task"]["done"], true);

        // Turning done off clears the stamp both in the row and in the response.
        let (s, body) = call(&client, &token, &base, reqwest::Method::PATCH, &format!("/v1/tasks/{task_id}"), json!({ "done": false })).await;
        assert_eq!(s, 200);
        assert!(body["done_datetime"].is_null());
        let (_, task) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/tasks/{task_id}"), json!({})).await;
        assert!(task["task"].as_object().unwrap().get("done_datetime").is_none()); // omitted when cleared

        // Unknown ids and blank names are rejected.
        let (s, _) = call(&client, &token, &base, reqwest::Method::POST, "/v1/tasks/999999/checklists", json!({ "name": "x" })).await;
        assert_eq!(s, 404);
        let (s, _) = call(&client, &token, &base, reqwest::Method::PATCH, "/v1/checklists/999999", json!({ "name": "x" })).await;
        assert_eq!(s, 404);
        let (s, _) = call(&client, &token, &base, reqwest::Method::POST, "/v1/checklists/999999/todos", json!({ "name": "x" })).await;
        assert_eq!(s, 404);
        let (s, _) = call(&client, &token, &base, reqwest::Method::PATCH, "/v1/todos/999999", json!({ "done": true })).await;
        assert_eq!(s, 404);
        let (s, _) = call(&client, &token, &base, reqwest::Method::DELETE, "/v1/todos/999999", json!({})).await;
        assert_eq!(s, 404);
        let (s, _) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/tasks/{task_id}/checklists"), json!({ "name": "   " })).await;
        assert_eq!(s, 400);

        // --- Milestones: list → category CRUD → milestone CRUD → card links.
        let (s, ms) = call(&client, &token, &base, reqwest::Method::POST, "/v1/milestones", json!({})).await;
        assert_eq!(s, 200);
        assert!(ms.as_array().unwrap().is_empty()); // fresh workspace

        let (_, cat) = call(&client, &token, &base, reqwest::Method::POST, "/v1/milestone-categories", json!({ "name": "Release" })).await;
        let category_id = cat["id"].as_i64().unwrap();

        let (s, _) = call(&client, &token, &base, reqwest::Method::PATCH, &format!("/v1/milestone-categories/{category_id}"), json!({ "name": "Ship it", "color": "#123456" })).await;
        assert_eq!(s, 200);

        let (_, ms) = call(&client, &token, &base, reqwest::Method::POST, "/v1/milestones", json!({})).await;
        assert_eq!(ms[0]["name"], "Ship it");
        assert_eq!(ms[0]["color"], "#123456");

        let (_, m) = call(&client, &token, &base, reqwest::Method::POST, "/v1/milestones/create", json!({ "category_id": category_id, "name": "Beta" })).await;
        let milestone_id = m["id"].as_i64().unwrap();

        // Edit: description + due date + done in one call.
        let (s, body) = call(&client, &token, &base, reqwest::Method::PATCH, &format!("/v1/milestones/{milestone_id}"), json!({ "description": "beta notes", "due_datetime": "2026-12-01T00:00:00Z", "done": true })).await;
        assert_eq!(s, 200);
        assert_eq!(body["done"], true);

        let (_, ms) = call(&client, &token, &base, reqwest::Method::POST, "/v1/milestones", json!({})).await;
        let m0 = &ms[0]["milestones"][0];
        assert_eq!(m0["name"], "Beta");
        assert_eq!(m0["description"], "beta notes");
        assert_eq!(m0["due_datetime"], "2026-12-01T00:00:00Z");
        assert_eq!(m0["done"], true);

        // Link the card to the milestone; the task detail must show it.
        let (s, _) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/tasks/{task_id}/milestones"), json!({ "milestone_id": milestone_id })).await;
        assert_eq!(s, 200);
        let (_, task) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/tasks/{task_id}"), json!({})).await;
        assert_eq!(task["task"]["milestones"][0]["id"], milestone_id);

        // Unlink again.
        let (s, _) = call(&client, &token, &base, reqwest::Method::DELETE, &format!("/v1/tasks/{task_id}/milestones/{milestone_id}"), json!({})).await;
        assert_eq!(s, 200);
        let (_, task) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/tasks/{task_id}"), json!({})).await;
        assert!(task["task"]["milestones"].as_array().unwrap().is_empty());

        // Clearing the due date removes it from the row.
        let (s, _) = call(&client, &token, &base, reqwest::Method::PATCH, &format!("/v1/milestones/{milestone_id}"), json!({ "due_datetime": "" })).await;
        assert_eq!(s, 200);
        let (_, ms) = call(&client, &token, &base, reqwest::Method::POST, "/v1/milestones", json!({})).await;
        assert!(ms[0]["milestones"][0].get("due_datetime").is_none());

        // Delete the milestone and its category.
        let (s, _) = call(&client, &token, &base, reqwest::Method::DELETE, &format!("/v1/milestones/{milestone_id}"), json!({})).await;
        assert_eq!(s, 200);
        let (_, ms) = call(&client, &token, &base, reqwest::Method::POST, "/v1/milestones", json!({})).await;
        assert!(ms[0]["milestones"].as_array().unwrap().is_empty());

        let (s, _) = call(&client, &token, &base, reqwest::Method::DELETE, &format!("/v1/milestone-categories/{category_id}"), json!({})).await;
        assert_eq!(s, 200);
        let (_, ms) = call(&client, &token, &base, reqwest::Method::POST, "/v1/milestones", json!({})).await;
        assert!(ms.as_array().unwrap().is_empty());

        // Unknown ids are rejected.
        let (s, _) = call(&client, &token, &base, reqwest::Method::PATCH, "/v1/milestones/999999", json!({ "name": "ghost" })).await;
        assert_eq!(s, 404);
        let (s, _) = call(&client, &token, &base, reqwest::Method::DELETE, "/v1/milestones/999999", json!({})).await;
        assert_eq!(s, 404);
        let (s, _) = call(&client, &token, &base, reqwest::Method::PATCH, "/v1/milestone-categories/999999", json!({ "name": "ghost" })).await;
        assert_eq!(s, 404);
        let (s, _) = call(&client, &token, &base, reqwest::Method::DELETE, "/v1/milestone-categories/999999", json!({})).await;
        assert_eq!(s, 404);
        let (s, _) = call(&client, &token, &base, reqwest::Method::POST, &format!("/v1/tasks/{task_id}/milestones"), json!({ "milestone_id": 999999 })).await;
        assert_eq!(s, 404);

        server.abort();
    }

    /// Companion-facing registry listings (task 211): `/v1/workspaces` and
    /// `/v1/workspace-groups` expose names, paths and the folder hierarchy only after
    /// authorization — exactly what the Android connection dialog renders as a nested tree.
    #[tokio::test]
    async fn workspace_and_group_listing_round_trip_for_companions() {
        let dir = temp_dir();
        let _env = with_data_dir(&dir);

        // Two registered workspaces plus a nested folder; one workspace per level.
        let ws_a = dir.join("alpha.sqlite");
        let ws_b = dir.join("beta.sqlite");
        let mut reg = workspace::Registry { workspaces: vec![ws_a.to_string_lossy().into_owned(), ws_b.to_string_lossy().into_owned()], active: Some(ws_a.to_string_lossy().into_owned()), ..Default::default() };
        let top = workspace::create_group(&mut reg, "Projects", None).unwrap();
        let sub = workspace::create_group(&mut reg, "Client A", Some(top.id)).unwrap();
        reg.group_of.insert(ws_a.to_string_lossy().into_owned(), sub.id);
        reg.group_of.insert(ws_b.to_string_lossy().into_owned(), top.id);
        reg.save(&workspace::registry_file()).unwrap();

        let port = free_port().await;
        let server = tokio::spawn(async move { serve_with_companion(port, None).await });

        install_crypto_provider();
        let client = reqwest::Client::new();
        let base = format!("http://127.0.0.1:{port}");
        // Wait for the listener; any response (even 401) proves it is up.
        let mut up = false;
        for _ in 0..100 {
            if client.get(format!("{base}/v1/health")).send().await.is_ok() { up = true; break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(up, "loopback API did not come up on port {port}");

        // Both listings stay hidden without a token.
        let anon = client.post(format!("{base}/v1/workspaces")).send().await.unwrap();
        assert_eq!(anon.status(), 401);
        let anon = client.post(format!("{base}/v1/workspace-groups")).send().await.unwrap();
        assert_eq!(anon.status(), 401);

        let token = std::fs::read_to_string(workspace::api_token_file()).unwrap().trim().to_string();
        async fn call(client: &reqwest::Client, token: &str, base: &str, path: &str) -> (u16, Value) {
            let resp = client.post(format!("{base}{path}")).bearer_auth(token).json(&json!({})).send().await.unwrap();
            let status = resp.status().as_u16();
            let value: Value = resp.json().await.unwrap_or(Value::Null);
            (status, value)
        }

        // The workspace listing keeps registry order and carries group + active flags.
        let (s, ws) = call(&client, &token, &base, "/v1/workspaces").await;
        assert_eq!(s, 200);
        assert_eq!(ws.as_array().unwrap().len(), 2);
        assert_eq!(ws[0]["name"], "alpha");
        assert_eq!(ws[0]["path"], ws_a.to_string_lossy().into_owned());
        assert_eq!(ws[0]["alias"], "alpha");
        assert_eq!(ws[0]["group_id"], sub.id);
        assert_eq!(ws[0]["active"], true);
        assert_eq!(ws[0]["default"], false);
        assert_eq!(ws[1]["name"], "beta");
        assert_eq!(ws[1]["group_id"], top.id);
        assert_eq!(ws[1]["active"], false);

        // The group listing keeps the folder hierarchy (parent link + stable alias).
        let (s, groups) = call(&client, &token, &base, "/v1/workspace-groups").await;
        assert_eq!(s, 200);
        assert_eq!(groups.as_array().unwrap().len(), 2);
        assert_eq!(groups[0]["name"], "Projects");
        assert_eq!(groups[0]["alias"], "projects");
        assert!(groups[0]["parent_id"].is_null());
        assert_eq!(groups[1]["name"], "Client A");
        assert_eq!(groups[1]["parent_id"], top.id);

        server.abort();
    }

    /// `template: "default"` (MCP `taskitty_create_board`, a new project's "General" board) gives the
    /// board the same lists, Done/Doing/On Hold routing and tags (with duration bands) as the desktop
    /// presets, all from the shared template, and returns every new id; unknown templates are refused.
    #[tokio::test]
    async fn create_board_with_default_template_makes_lists_routing_and_tags() {
        let dir = temp_dir();
        let _env = with_data_dir(&dir);
        let ws = dir.join("ws.sqlite");
        let mut reg = workspace::Registry { workspaces: vec![ws.to_string_lossy().into_owned()], active: Some(ws.to_string_lossy().into_owned()), ..Default::default() };
        reg.save(&workspace::registry_file()).unwrap();
        let port = free_port().await;
        let server = tokio::spawn(async move { serve_with_companion(port, None).await });
        install_crypto_provider();
        let client = reqwest::Client::new();
        let base = format!("http://127.0.0.1:{port}");
        let mut up = false;
        for _ in 0..100 {
            if client.get(format!("{base}/v1/health")).send().await.is_ok() { up = true; break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(up, "loopback API did not come up on port {port}");
        let token = std::fs::read_to_string(workspace::api_token_file()).unwrap().trim().to_string();
        async fn call(client: &reqwest::Client, token: &str, base: &str, method: reqwest::Method, path: &str, body: Value) -> (u16, Value) {
            let resp = client.request(method, format!("{base}{path}")).bearer_auth(token).json(&body).send().await.unwrap();
            let status = resp.status().as_u16();
            (status, resp.json().await.unwrap_or(Value::Null))
        }
        let post = reqwest::Method::POST;

        let (s, r) = call(&client, &token, &base, post.clone(), "/v1/boards/create", json!({ "name": "General", "template": "default" })).await;
        assert_eq!(s, 200, "{r}");
        let board = r["id"].as_i64().unwrap();
        let names = |key: &str| r[key].as_array().unwrap().iter().map(|v| v["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names("lists"), taskitty_model::board_template::default_lists().unwrap());
        let tag_names: Vec<String> = taskitty_model::board_template::default_tags().unwrap().into_iter().map(|t| t.name).collect();
        assert_eq!(names("tags"), tag_names);
        let list_id = |name: &str| r["lists"].as_array().unwrap().iter().find(|v| v["name"] == name).unwrap()["id"].as_i64().unwrap();

        let db = AppDb::open(&ws).unwrap();
        let loaded = db.with_conn(|conn| query::load_board(conn, board)).unwrap();
        assert_eq!(loaded.lists.len(), names("lists").len());
        assert!(loaded.move_card_on_mark_done && loaded.move_card_on_mark_doing && loaded.move_card_on_mark_on_hold);
        assert_eq!(loaded.move_card_on_mark_done_to_list_id, list_id("Done"));
        assert_eq!(loaded.move_card_on_mark_doing_to_list_id, list_id("Doing"));
        assert_eq!(loaded.move_card_on_mark_on_hold_to_list_id, list_id("On Hold"));
        assert_eq!(r["workflow"]["doing_list_id"].as_i64(), Some(list_id("Doing")));
        let short = loaded.tags.iter().find(|t| t.name == "Short task").unwrap();
        assert!(short.use_estimated_completion_duration);
        assert_eq!((short.min_estimated_completion_time, short.max_estimated_completion_time), (0.25, 1.0));
        assert_eq!(loaded.tags.iter().find(|t| t.name == "Feature").unwrap().color.as_deref(), Some("#ff9933"));

        // The routing works: a task marked doing moves from Normal Priority into Doing.
        let (_, t) = call(&client, &token, &base, post.clone(), "/v1/tasks", json!({ "list_id": list_id("Normal Priority"), "name": "first" })).await;
        let task = t["id"].as_i64().unwrap();
        let (s, _) = call(&client, &token, &base, reqwest::Method::PATCH, &format!("/v1/tasks/{task}"), json!({ "doing": true })).await;
        assert_eq!(s, 200);
        let in_list: i64 = db.with_conn(|conn| conn.query_row("SELECT list_id FROM card WHERE id = ?", [task], |row| row.get(0))).unwrap();
        assert_eq!(in_list, list_id("Doing"));

        // Without a template the board stays empty; an unknown template is refused and stores nothing.
        let (s, r) = call(&client, &token, &base, post.clone(), "/v1/boards/create", json!({ "name": "Empty" })).await;
        assert_eq!(s, 200);
        assert!(r.get("lists").is_none());
        let before: i64 = db.with_conn(|conn| conn.query_row("SELECT COUNT(*) FROM board", [], |row| row.get(0))).unwrap();
        let (s, _) = call(&client, &token, &base, post.clone(), "/v1/boards/create", json!({ "name": "Odd", "template": "scrum" })).await;
        assert_eq!(s, 400);
        let after: i64 = db.with_conn(|conn| conn.query_row("SELECT COUNT(*) FROM board", [], |row| row.get(0))).unwrap();
        assert_eq!(before, after);
        server.abort();
    }

    /// MCP state changes (PATCH done/doing/on_hold, what `taskitty_set_task_state`,
    /// `taskitty_start_work` and `taskitty_finish_work` send) follow the board's
    /// Workflow routing like the desktop toggles; with routing off nothing moves; and
    /// follow-up tasks from a finishing reflection never land in Doing.
    #[tokio::test]
    async fn state_changes_follow_workflow_routing_and_follow_ups_skip_doing() {
        let dir = temp_dir();
        let _env = with_data_dir(&dir);
        let ws = dir.join("ws.sqlite");
        let mut reg = workspace::Registry { workspaces: vec![ws.to_string_lossy().into_owned()], active: Some(ws.to_string_lossy().into_owned()), ..Default::default() };
        reg.save(&workspace::registry_file()).unwrap();

        let port = free_port().await;
        let server = tokio::spawn(async move { serve_with_companion(port, None).await });
        install_crypto_provider();
        let client = reqwest::Client::new();
        let base = format!("http://127.0.0.1:{port}");
        let mut up = false;
        for _ in 0..100 {
            if client.get(format!("{base}/v1/health")).send().await.is_ok() { up = true; break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(up, "loopback API did not come up on port {port}");
        let token = std::fs::read_to_string(workspace::api_token_file()).unwrap().trim().to_string();
        async fn call(client: &reqwest::Client, token: &str, base: &str, method: reqwest::Method, path: &str, body: Value) -> (u16, Value) {
            let resp = client.request(method, format!("{base}{path}")).bearer_auth(token).json(&body).send().await.unwrap();
            let status = resp.status().as_u16();
            (status, resp.json().await.unwrap_or(Value::Null))
        }
        let post = reqwest::Method::POST;
        let patch = reqwest::Method::PATCH;

        // Bottlefield's layout: Done, Under Review, Doing, Backlog, High/Normal Priority, On Hold.
        let (_, b) = call(&client, &token, &base, post.clone(), "/v1/boards/create", json!({ "name": "Routed" })).await;
        let board = b["id"].as_i64().unwrap();
        let mut list = std::collections::HashMap::new();
        for name in ["Done", "Under Review", "Doing", "Backlog", "High Priority", "Normal Priority", "On Hold"] {
            let (_, l) = call(&client, &token, &base, post.clone(), "/v1/lists", json!({ "board_id": board, "name": name })).await;
            list.insert(name, l["id"].as_i64().unwrap());
        }
        let db = AppDb::open(&ws).unwrap();
        db.with_conn(|conn| mutate::save_board_workflow_rules(conn, board, true, list["Done"], true, list["Doing"], true, list["On Hold"])).unwrap();
        let card = |id: i64| db.with_conn(|conn| conn.query_row(
            "SELECT list_id, done, doing, onhold FROM card WHERE id = ?", [id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? != 0, r.get::<_, i64>(2)? != 0, r.get::<_, i64>(3)? != 0)),
        )).unwrap();
        async fn add(client: &reqwest::Client, token: &str, base: &str, list_id: i64, name: &str) -> i64 {
            call(client, token, base, reqwest::Method::POST, "/v1/tasks", json!({ "list_id": list_id, "name": name })).await.1["id"].as_i64().unwrap()
        }

        // start_work on an existing task elsewhere: doing moves it into Doing.
        let task = add(&client, &token, &base, list["Normal Priority"], "picked up").await;
        let (s, _) = call(&client, &token, &base, patch.clone(), &format!("/v1/tasks/{task}"), json!({ "doing": true })).await;
        assert_eq!(s, 200);
        assert_eq!(card(task), (list["Doing"], false, true, false));

        // finish_work: the reflection (with todos) first, then done.
        let (s, r) = call(&client, &token, &base, post.clone(), &format!("/v1/tasks/{task}/reflections"),
            json!({ "findings": "Verified: test", "todos": "first follow-up\nsecond follow-up", "create_follow_up_task": true })).await;
        assert_eq!(s, 200, "{r}");
        let mut follow_ups: Vec<i64> = r["todo_task_ids"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
        follow_ups.push(r["follow_up_task_id"].as_i64().unwrap());
        assert_eq!(follow_ups.len(), 3);
        for id in follow_ups {
            assert_eq!(card(id), (list["Normal Priority"], false, false, false), "follow-up {id} must not land in Doing");
            let links = db.with_conn(|c| crate::links::list_task_links(c, id)).unwrap();
            assert!(links.iter().any(|l| l.kind == taskitty_model::TaskLinkKind::FollowUp && l.outgoing && l.to_card_id == task),
                "follow-up {id} must link back to {task}: {links:?}");
        }
        let (s, d) = call(&client, &token, &base, patch.clone(), &format!("/v1/tasks/{task}"), json!({ "done": true })).await;
        assert_eq!(s, 200);
        assert!(d["done_datetime"].as_str().is_some());
        assert_eq!(card(task), (list["Done"], true, false, false));

        // A done card left in Doing (an earlier failed move) is routed by a repeated "done".
        let stuck = add(&client, &token, &base, list["Doing"], "done but stuck").await;
        db.with_conn(|conn| conn.execute("UPDATE card SET done = 1, doing = 1 WHERE id = ?", [stuck])).unwrap();
        call(&client, &token, &base, patch.clone(), &format!("/v1/tasks/{stuck}"), json!({ "done": true })).await;
        assert_eq!(card(stuck), (list["Done"], true, false, false));

        // On hold goes to On Hold and stops doing.
        let parked = add(&client, &token, &base, list["Backlog"], "parked").await;
        call(&client, &token, &base, patch.clone(), &format!("/v1/tasks/{parked}"), json!({ "doing": true })).await;
        call(&client, &token, &base, patch.clone(), &format!("/v1/tasks/{parked}"), json!({ "on_hold": true })).await;
        assert_eq!(card(parked), (list["On Hold"], false, false, true));

        // Turning a flag off never moves the card.
        call(&client, &token, &base, patch.clone(), &format!("/v1/tasks/{task}"), json!({ "done": false })).await;
        assert_eq!(card(task), (list["Done"], false, false, false));

        // A reflection on a card outside the routing targets keeps its todos in that list.
        let plain = add(&client, &token, &base, list["Backlog"], "backlog card").await;
        let (_, r) = call(&client, &token, &base, post.clone(), &format!("/v1/tasks/{plain}/reflections"), json!({ "todos": "stays here" })).await;
        assert_eq!(card(r["todo_task_ids"][0].as_i64().unwrap()).0, list["Backlog"]);

        // Routing off: state changes leave the card where it is.
        db.with_conn(|conn| mutate::save_board_workflow_rules(conn, board, false, list["Done"], false, list["Doing"], false, list["On Hold"])).unwrap();
        let unrouted = add(&client, &token, &base, list["Doing"], "unrouted").await;
        call(&client, &token, &base, patch.clone(), &format!("/v1/tasks/{unrouted}"), json!({ "done": true })).await;
        assert_eq!(card(unrouted), (list["Doing"], true, false, false));
        let elsewhere = add(&client, &token, &base, list["Backlog"], "unrouted doing").await;
        call(&client, &token, &base, patch.clone(), &format!("/v1/tasks/{elsewhere}"), json!({ "doing": true, "on_hold": true })).await;
        assert_eq!(card(elsewhere).0, list["Backlog"]);
        let (_, r) = call(&client, &token, &base, post.clone(), &format!("/v1/tasks/{unrouted}/reflections"), json!({ "todos": "same list" })).await;
        assert_eq!(card(r["todo_task_ids"][0].as_i64().unwrap()).0, list["Doing"]);

        server.abort();
    }

    /// Graph export (Taskitty and Graphify formats), link CRUD with rule errors as
    /// 400s, and mentions, the routes the CLI and MCP use (task #341).
    #[tokio::test]
    async fn graph_and_link_routes() {
        let dir = temp_dir();
        let _env = with_data_dir(&dir);
        let ws = dir.join("ws.sqlite");
        let mut reg = workspace::Registry { workspaces: vec![ws.to_string_lossy().into_owned()], active: Some(ws.to_string_lossy().into_owned()), ..Default::default() };
        reg.save(&workspace::registry_file()).unwrap();
        let port = free_port().await;
        let server = tokio::spawn(async move { serve_with_companion(port, None).await });
        install_crypto_provider();
        let client = reqwest::Client::new();
        let base = format!("http://127.0.0.1:{port}");
        for _ in 0..100 {
            if client.get(format!("{base}/v1/health")).send().await.is_ok() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let token = std::fs::read_to_string(workspace::api_token_file()).unwrap().trim().to_string();
        async fn call(client: &reqwest::Client, token: &str, base: &str, method: reqwest::Method, path: &str, body: Value) -> (u16, Value) {
            let resp = client.request(method, format!("{base}{path}")).bearer_auth(token).json(&body).send().await.unwrap();
            let status = resp.status().as_u16();
            (status, resp.json().await.unwrap_or(Value::Null))
        }
        let post = reqwest::Method::POST;
        let delete = reqwest::Method::DELETE;
        let (_, b) = call(&client, &token, &base, post.clone(), "/v1/boards/create", json!({ "name": "Graph" })).await;
        let board = b["id"].as_i64().unwrap();
        let db = AppDb::open(&ws).unwrap();
        let list = db.with_conn(|c| mutate::add_list(c, board, "Todo")).unwrap();
        let a = db.with_conn(|c| mutate::add_task(c, list, "A")).unwrap();
        let t = db.with_conn(|c| mutate::add_task(c, list, "B")).unwrap();
        db.with_conn(|c| mutate::add_comment(c, t, &format!("see #tk:task:{a}"))).unwrap();

        let (s, r) = call(&client, &token, &base, post.clone(), "/v1/links", json!({ "from": a, "to": t, "kind": "blocks" })).await;
        assert_eq!(s, 200, "{r}");
        let link = r["id"].as_i64().unwrap();
        let (s, r) = call(&client, &token, &base, post.clone(), "/v1/links", json!({ "from": t, "to": a, "kind": "blocks" })).await;
        assert_eq!((s, r["error"].as_str()), (400, Some("that link would create a loop")), "{r}");
        let (s, r) = call(&client, &token, &base, post.clone(), "/v1/links", json!({ "from": t, "to": a, "kind": "depends" })).await;
        assert_eq!(s, 400, "{r}");

        let (s, r) = call(&client, &token, &base, post.clone(), &format!("/v1/tasks/{t}/links"), json!({})).await;
        assert_eq!(s, 200);
        assert_eq!(r["links"][0]["other_id"], a);
        let (_, r) = call(&client, &token, &base, post.clone(), &format!("/v1/tasks/{a}/mentions"), json!({})).await;
        assert_eq!(r["mentioned_in"][0]["id"], t);

        let (s, g) = call(&client, &token, &base, post.clone(), "/v1/graph", json!({ "filter": { "node_kinds": ["task"] } })).await;
        assert_eq!(s, 200, "{g}");
        assert_eq!(g["nodes"].as_array().unwrap().len(), 2);
        assert_eq!(g["edges"].as_array().unwrap().len(), 2);
        let (_, g) = call(&client, &token, &base, post.clone(), "/v1/graph", json!({ "format": "graphify" })).await;
        assert_eq!(g["graph"]["generator"], "taskitty");
        assert!(g["links"].as_array().unwrap().iter().any(|l| l["relation"] == "blocks"));
        let (s, _) = call(&client, &token, &base, post.clone(), "/v1/graph", json!({ "format": "dot" })).await;
        assert_eq!(s, 400);

        let (s, _) = call(&client, &token, &base, delete.clone(), &format!("/v1/links/{link}"), json!({})).await;
        assert_eq!(s, 200);
        let (s, _) = call(&client, &token, &base, post.clone(), "/v1/tasks/99999/links", json!({})).await;
        assert_eq!(s, 404, "a missing task is not 'no links'");
        let (s, _) = call(&client, &token, &base, post.clone(), "/v1/tasks/99999/mentions", json!({})).await;
        assert_eq!(s, 404);

        let (s, _) = call(&client, &token, &base, delete, &format!("/v1/links/{link}"), json!({})).await;
        assert_eq!(s, 404);
        server.abort();
    }

    /// The Mind map and Flow chart routes over HTTP, against a registered temp
    /// workspace: a tree added in one call (laid out tidy), edits, removal that
    /// moves children up, and a flow chart saved from a minimal document and
    /// read back complete enough for the view to parse.
    #[tokio::test]
    async fn mindmap_and_flowchart_routes_round_trip() {
        let dir = temp_dir();
        let _env = with_data_dir(&dir);
        let workspace_path = dir.join("canvas.sqlite").to_string_lossy().into_owned();
        workspace::Registry { workspaces: vec![workspace_path.clone()], ..Default::default() }.save(&workspace::registry_file()).unwrap();
        let state = ApiState {
            token: Arc::new("desktop-token".into()),
            devices: Arc::new(store_in(&dir)),
            mutations: Arc::new(MutationStore::new(dir.join("mutations.json"))),
            revisions: Arc::new(RevisionLog::new(dir.join("revisions.json"))),
            companion_only: false,
            secure_transport: true,
        };
        let app = build_loopback_router(state);
        let call = |method: &'static str, uri: String, mut body: Value| {
            body["workspace"] = json!(workspace_path.clone());
            let app = app.clone();
            async move {
                let response = app.oneshot(Request::builder().method(method).uri(uri)
                    .header(AUTHORIZATION, "Bearer desktop-token").header(CONTENT_TYPE, "application/json")
                    .body(Body::from(body.to_string())).unwrap()).await.unwrap();
                let status = response.status();
                let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
                (status, serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null))
            }
        };

        let (status, added) = call("POST", "/v1/mindmap/thoughts".into(), json!({ "thoughts": [
            { "title": "Unlocks", "children": [{ "title": "Level 5", "body": "first gun" }, { "title": "Level 10", "children": [{ "title": "Skins" }] }] }
        ] })).await;
        assert_eq!(status, StatusCode::OK, "{added}");
        assert_eq!(added["count"], 4);
        let root = added["tree"][0]["id"].as_i64().unwrap();
        let level5 = added["tree"][0]["children"][0]["id"].as_i64().unwrap();
        let level10 = added["tree"][0]["children"][1]["id"].as_i64().unwrap();
        let (_, list) = call("POST", "/v1/mindmap".into(), json!({})).await;
        let at = |id: i64| list.as_array().unwrap().iter().find(|t| t["id"] == id).cloned().unwrap();
        assert_eq!((at(root)["x"].as_f64(), at(root)["y"].as_f64()), (Some(400.0), Some(300.0)));
        assert_eq!(at(level10)["parent_id"], root);
        assert!(at(level5)["x"].as_f64().unwrap() != at(level10)["x"].as_f64().unwrap(), "branches balance left and right");

        // Under an existing thought, refused typos and cycles.
        let (status, _) = call("POST", "/v1/mindmap/thoughts".into(), json!({ "parent_id": level5, "thoughts": [{ "title": "Scope" }] })).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = call("POST", "/v1/mindmap/thoughts".into(), json!({ "thoughts": [{ "title": "x", "note": "typo" }] })).await;
        assert!(status.is_client_error());
        let (status, _) = call("PATCH", format!("/v1/mindmap/thoughts/{root}"), json!({ "parent_id": level10 })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, edited) = call("PATCH", format!("/v1/mindmap/thoughts/{level5}"), json!({ "title": "Level 5: Pistol", "body": null })).await;
        assert_eq!(status, StatusCode::OK, "{edited}");
        assert_eq!(edited["title"], "Level 5: Pistol");
        assert!(edited.get("body").is_none());

        // Removing Level 10 moves Skins up to the topic; recursive removes the rest.
        let (_, removed) = call("DELETE", format!("/v1/mindmap/thoughts/{level10}"), json!({})).await;
        assert_eq!(removed["removed"], json!([level10]));
        let skins = removed["movedUp"][0].as_i64().unwrap();
        let (_, list) = call("POST", "/v1/mindmap".into(), json!({})).await;
        assert_eq!(list.as_array().unwrap().iter().find(|t| t["id"] == skins).unwrap()["parent_id"], root);
        let (_, tidy) = call("POST", "/v1/mindmap/tidy".into(), json!({})).await;
        assert!(tidy["moved"].as_u64().is_some());
        call("DELETE", format!("/v1/mindmap/thoughts/{root}"), json!({ "recursive": true })).await;
        let (_, list) = call("POST", "/v1/mindmap".into(), json!({})).await;
        assert_eq!(list, json!([]));

        // Flow chart: missing until saved, then complete and laid out.
        let (_, empty) = call("POST", "/v1/flowchart".into(), json!({})).await;
        assert_eq!(empty["exists"], false);
        let (status, saved) = call("POST", "/v1/flowchart/save".into(), json!({ "title": "Unlock flow", "document": {
            "nodes": [{ "id": 1, "title": "Play" }, { "id": 2, "title": "Rank up", "kind": "Worker" }],
            "edges": [{ "from": 1, "to": 2, "label": "XP" }],
            "groups": [{ "title": "PROGRESSION", "nodeIds": [1, 2] }]
        } })).await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        assert_eq!((saved["nodes"].as_u64(), saved["autoPlaced"].as_u64()), (Some(2), Some(2)));
        let (_, chart) = call("POST", "/v1/flowchart".into(), json!({})).await;
        assert_eq!(chart["title"], "Unlock flow");
        let payload: taskitty_model::flowchart_doc::FlowPayload = serde_json::from_value(chart["document"].clone()).expect("the view's strict payload parses");
        assert_eq!(payload.nodes[1].icon, "⚙");
        assert_eq!(payload.edges[0].route, "curve");
        let (status, refused) = call("POST", "/v1/flowchart/save".into(), json!({ "title": "Bad", "document": { "nodes": [{ "id": 1, "title": "a" }], "edges": [{ "from": 1, "to": 9 }] } })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(refused.to_string().contains("edges[0].to 9"), "{refused}");
    }
}
