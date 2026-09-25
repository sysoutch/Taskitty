//! Local automation API shared by the desktop app and `taskitty-api` binary.
//!
//! This deliberately binds only to loopback. It accepts the app's persisted
//! active workspace by default; an explicit workspace must already be known in
//! `workspaces.json`, so the API cannot be used as a generic SQLite opener.

use std::{net::SocketAddr, path::PathBuf, sync::Arc};

use axum::{
    extract::{Path, State},
    http::{header::AUTHORIZATION, HeaderMap, StatusCode},
    routing::{get, patch, post},
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use getrandom::fill;
use serde::Deserialize;
use serde_json::{json, Value};
use taskitty_model::{Board, CardFilter, ExportFormat, ExportScope, List, Member, Tag, Task};

use crate::{db::AppDb, mutate, query, workspace, xworkspace};

const DEFAULT_PORT: u16 = 38_473;

#[derive(Clone)]
struct ApiState { token: Arc<String> }

#[derive(Debug)]
struct ApiError(StatusCode, String);

impl ApiError {
    fn bad(message: impl Into<String>) -> Self { Self(StatusCode::BAD_REQUEST, message.into()) }
    fn not_found(message: impl Into<String>) -> Self { Self(StatusCode::NOT_FOUND, message.into()) }
    fn unauthorized() -> Self { Self(StatusCode::UNAUTHORIZED, "missing or invalid bearer token".into()) }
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
struct CreateBoard { name: String, description: Option<String>, workspace: Option<String> }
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
#[derive(Deserialize)]
struct CreateMember { name: String, description: Option<String>, workspace: Option<String> }
#[derive(Deserialize)]
struct TaskMember { member_id: i64, workspace: Option<String> }
#[derive(Deserialize)]
struct UploadAttachment { name: String, data_base64: String, workspace: Option<String> }

/// Request to create a new workflow database in Taskitty's data directory and register it
/// (mirrors the desktop "New workspace" action). `group_id` / `group_alias` optionally assign
/// the fresh workspace to a named group right away; the alias accepts `web-tools` or
/// `#tk:workspacegroup-web-tools`.
#[derive(Deserialize)]
struct CreateWorkspace {
    name: String,
    #[serde(default)]
    group_id: Option<i64>,
    #[serde(default)]
    group_alias: Option<String>,
}

/// Request to move a registered workspace into (or out of) a named group. The workspace is given
/// by its registered path or stable alias (`#tk:workspace-<alias>`). Exactly one of `group_id`,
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
/// (missing = off).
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

fn default_export_format() -> ExportFormat {
    // API/CLI board exports default to one file per list (card 132).
    ExportFormat::Lists
}

fn authorize(headers: &HeaderMap, state: &ApiState) -> Result<(), ApiError> {
    let value = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or_default();
    if value.strip_prefix("Bearer ") == Some(state.token.as_str()) { Ok(()) } else { Err(ApiError::unauthorized()) }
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
static REGISTRY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Resolves the target group of a request: an explicit id wins, otherwise the stable alias
/// (`#tk:workspacegroup-<alias>` or bare alias). `(None, None)` means "no assignment requested".
fn resolve_group(reg: &workspace::Registry, id: Option<i64>, alias: Option<&str>) -> Result<Option<i64>, ApiError> {
    match (id, alias) {
        (Some(_), Some(_)) => Err(ApiError::bad("pass either an id or an alias, not both")),
        (Some(id), None) => {
            if reg.groups.iter().any(|g| g.id == id) { Ok(Some(id)) } else { Err(ApiError::not_found(format!("no workspace group with id {id}"))) }
        }
        (None, Some(raw)) => {
            let alias = raw.trim().strip_prefix("#tk:workspacegroup-").unwrap_or(raw.trim());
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

/// Resolves a registered workspace by path or stable alias (`#tk:workspace-<alias>` or bare
/// alias). Returns the registry's own spelling of the path.
fn resolve_workspace_path(reg: &workspace::Registry, raw: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if let Some(key) = reg.workspaces.iter().find(|x| workspace::same_path_str(x, trimmed)) {
        return Ok(key.clone());
    }
    let alias = trimmed.strip_prefix("#tk:workspace-").unwrap_or(trimmed);
    if let Some((key, _)) = reg.aliases.iter().find(|(_, a)| a.eq_ignore_ascii_case(alias)) {
        return Ok(key.clone());
    }
    Err(ApiError::not_found(format!("workspace '{trimmed}' is not registered (no matching path or alias)")))
}

fn loaded_task(conn: &rusqlite::Connection, task_id: i64) -> Result<Task, ApiError> {
    let board_id: i64 = conn.query_row(
        "SELECT l.board_id FROM card c JOIN list l ON l.id = c.list_id WHERE c.id = ? AND c.deleted = 0",
        [task_id], |row| row.get(0),
    ).map_err(|_| ApiError::not_found("task not found"))?;
    query::load_board(conn, board_id)?.lists.into_iter().flat_map(|list| list.tasks)
        .find(|task| task.id == task_id).ok_or_else(|| ApiError::not_found("task not found"))
}

async fn health(headers: HeaderMap, State(state): State<ApiState>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    Ok(Json(json!({ "ok": true, "service": "taskitty-api" })))
}

/// Generates `taskitty.json` in an existing project directory. The workspace
/// must be registered; callers must explicitly opt into replacement.
async fn write_project_config(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<WriteProjectConfig>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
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
    let id = db.with_conn(|conn| mutate::create_board(conn, &req.name, req.description.as_deref()))?;
    Ok(Json(json!({ "id": id })))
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

async fn create_task(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<CreateTask>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; if req.name.trim().is_empty() { return Err(ApiError::bad("name is required")); }
    let db = db_for(req.workspace.as_deref())?; let id = db.with_conn(|conn| mutate::add_task_with_author(conn, req.list_id, &req.name, req.author_id))?;
    Ok(Json(json!({ "id": id })))
}

async fn edit_task(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<EditTask>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| {
        // Read current values from DB so we can decide whether to toggle or just set.
        let (cur_done, cur_doing, cur_on_hold): (i64, i64, i64) = conn.query_row(
            "SELECT done, doing, onhold FROM card WHERE id = ? AND deleted = 0", [id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
            },
        ).map_err(|_| ApiError::not_found("task not found"))?;

        // Handle workflow flags (done/doing/on_hold) via toggle_card_flag so auto-move rules fire.
        if let Some(done) = req.done {
            if done && cur_done == 0 {
                mutate::toggle_card_flag(conn, id, mutate::CardFlag::Done)?;
            } else if !done && cur_done != 0 {
                // Turn off: just set directly (no auto-move when flag turns off).
                conn.execute("UPDATE card SET done = 0, done_datetime = NULL WHERE id = ?", [id])?;
            }
        }
        if let Some(doing) = req.doing {
            if doing && cur_doing == 0 {
                mutate::toggle_card_flag(conn, id, mutate::CardFlag::Doing)?;
            } else if !doing && cur_doing != 0 {
                conn.execute("UPDATE card SET doing = 0 WHERE id = ?", [id])?;
            }
        }
        if let Some(on_hold) = req.on_hold {
            if on_hold && cur_on_hold == 0 {
                mutate::toggle_card_flag(conn, id, mutate::CardFlag::OnHold)?;
            } else if !on_hold && cur_on_hold != 0 {
                conn.execute("UPDATE card SET onhold = 0 WHERE id = ?", [id])?;
            }
        }

        // Non-workflow fields: still use save_task for name/description/hidden/due.
        let mut task = loaded_task(conn, id)?;
        if let Some(name) = req.name { task.name = name; }
        if let Some(description) = req.description { task.description = Some(description); }
        if let Some(hidden) = req.hidden { task.hidden = hidden; }
        if let Some(due) = req.due_datetime { task.has_due_date = !due.is_empty(); task.due_datetime = (!due.is_empty()).then_some(due); }
        if let Some(start) = req.start_datetime { task.has_start_date = !start.is_empty(); task.start_datetime = (!start.is_empty()).then_some(start); }
        mutate::save_task(conn, &task).map_err(ApiError::from)
    })?;
    Ok(Json(json!({ "id": id })))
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
        let new_id = {
            let s = src_db.conn();
            let mut d = dst_db.conn();
            xworkspace::move_task(&s, id, &mut d, req.list_id).map_err(ApiError::from)
        }?;
        return Ok(Json(json!({ "id": new_id, "listId": req.list_id, "workspace": dst_path })));
    }
    let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| {
        conn.query_row("SELECT id FROM card WHERE id = ? AND deleted = 0", [id], |r| r.get::<_, i64>(0))
            .map_err(|_| ApiError::not_found("task not found"))?;
        conn.query_row("SELECT id FROM list WHERE id = ?", [req.list_id], |r| r.get::<_, i64>(0))
            .map_err(|_| ApiError::not_found(format!("list {} not found", req.list_id)))?;
        mutate::move_task(conn, id, req.list_id, req.position).map_err(ApiError::from)
    })?;
    Ok(Json(json!({ "id": id, "listId": req.list_id })))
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
        let new_list = {
            let s = src_db.conn();
            let mut d = dst_db.conn();
            xworkspace::move_list(&s, id, &mut d, req.board_id).map_err(ApiError::from)
        }?;
        return Ok(Json(json!({ "id": new_list, "boardId": req.board_id, "workspace": dst_path })));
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
    let new_board = {
        let s = src_db.conn();
        let mut d = dst_db.conn();
        xworkspace::move_board(&s, id, &mut d).map_err(ApiError::from)
    }?;
    Ok(Json(json!({ "id": new_board, "workspace": dst_path })))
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
    let (comment_id, follow_up_task_id, blog_note_id, todo_task_ids) = db.with_conn(|conn| -> Result<(i64, Option<i64>, Option<i64>, Vec<i64>), ApiError> {
        let task = loaded_task(conn, id)?;
        // The completion note is stored as a card comment - the Progress Report convention.
        let comment_id = mutate::add_comment_with_author(conn, id, &note_text, req.author_id)?;
        // Todos become real tasks in the list the card was in when this request arrived
        // (the CLI convention calls reflections before `done`, so that is the source list).
        let mut todo_task_ids: Vec<i64> = vec![];
        if let Some(todos) = filled.iter().find(|(title, _)| *title == "Todos").map(|(_, text)| (*text).to_string()) {
            for title in taskitty_model::parse_todo_lines(&todos) {
                todo_task_ids.push(mutate::add_task_with_author(conn, task.list_id, &title, req.author_id)?);
            }
        }
        // Optional follow-up card in the same list; its description carries Todos (or Other).
        let mut follow_up_task_id: Option<i64> = None;
        if req.create_follow_up_task.unwrap_or(false) {
            let name = format!("Follow-up: {}", task.name);
            let new_id = mutate::add_task_with_author(conn, task.list_id, &name, req.author_id)?;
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
        Ok((comment_id, follow_up_task_id, blog_note_id, todo_task_ids))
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
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?; db.with_conn(|conn| mutate::add_tag_to_card(conn, id, req.tag_id))?; Ok(Json(json!({"task_id":id,"tag_id":req.tag_id})))
}
async fn remove_task_tag(headers: HeaderMap, State(state): State<ApiState>, Path((id, tag_id)): Path<(i64, i64)>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?; db.with_conn(|conn| mutate::remove_tag_from_card(conn, id, tag_id))?; Ok(Json(json!({"task_id":id,"tag_id":tag_id})))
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

/// Starts the loopback server. The desktop application is intentionally not
/// required: use the companion binary as a background process when automating.
pub async fn serve(port: u16) -> Result<(), String> {
    let state = ApiState { token: Arc::new(token().map_err(|e| e.1)?) };
    let app = Router::new()
        .route("/v1/health", get(health))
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
        .route("/v1/tasks/{id}/reflections", post(save_reflections))
        .route("/v1/tasks/{id}/attachments", post(attach_task))
        .route("/v1/tasks/{id}/move", post(move_task_api))
        .route("/v1/lists/{id}/move", post(move_list_api))
        .route("/v1/boards/{id}/move", post(move_board_api))
        .route("/v1/comments/{id}", patch(edit_comment).delete(delete_comment))
        .route("/v1/comments/{id}/attachments", post(attach_comment))
        .route("/v1/boards/{id}/tags", post(tags))
        .route("/v1/tags", post(create_tag))
        .route("/v1/tasks/{id}/tags", post(add_task_tag))
        .route("/v1/tasks/{id}/tags/{tag_id}", axum::routing::delete(remove_task_tag))
        .route("/v1/members", post(members))
        .route("/v1/members/create", post(create_member))
        .route("/v1/tasks/{id}/members", post(add_task_member))
        .route("/v1/tasks/{id}/members/{member_id}", axum::routing::delete(remove_task_member))
        .route("/v1/boards/{id}/members", post(add_board_member))
        .route("/v1/boards/{id}/members/{member_id}", axum::routing::delete(remove_board_member))
        .route("/v1/export/markdown", post(export_markdown))
        .with_state(state);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    eprintln!("Taskitty local API listening at http://{addr}");
    axum::serve(tokio::net::TcpListener::bind(addr).await.map_err(|e| e.to_string())?, app).await.map_err(|e| e.to_string())
}

pub fn default_port() -> u16 { std::env::var("TASKITTY_API_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_PORT) }
pub fn print_token() -> Result<(), String> { println!("{}", token().map_err(|e| e.1)?); Ok(()) }

/// Returns the persisted bearer token, generating one on first use. The desktop
/// app surfaces it in its settings overlay so released users can copy it without
/// touching files or terminals. Never log or commit it.
pub fn managed_token() -> Result<String, String> { token().map_err(|e| e.1) }
