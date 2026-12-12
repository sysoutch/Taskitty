//! Dev-mode HTTP server for the Taskitty frontend.
//!
//! Serves whatever `trunk build` wrote to `frontend/dist/` (wasm bundle,
//! minified CSS, static assets) on 127.0.0.1:3000 — handy for looking at the
//! UI in a plain browser. IPC calls fail there (no Tauri), which is fine for
//! browser-preview work; use `npm run dev` for full end-to-end testing. Run
//! `npm run wasm` first so `frontend/dist/` exists.

use std::{sync::Arc};

use axum::{extract::{Path, Query, State}, http::{header::ORIGIN, HeaderMap, StatusCode}, routing::{delete, get, post, put}, Json, Router};
use serde_json::{json, Value};
use taskitty_lib::{db::AppDb, graph, links, mutate, query, workspace};
use taskitty_model::Note;
use tower_http::services::{ServeDir, ServeFile};

#[derive(Clone)]
struct BrowserState { db: Arc<AppDb> }

fn active_db() -> Result<AppDb, String> {
    let registry = workspace::Registry::load(&workspace::registry_file());
    let path = registry.active.map(Into::into).unwrap_or_else(workspace::default_db_path);
    AppDb::open(&path).map_err(|error| error.to_string())
}

fn db_error(error: rusqlite::Error) -> (StatusCode, String) { (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()) }

fn reg_error(error: String) -> (StatusCode, String) { (StatusCode::BAD_REQUEST, error) }

async fn browser_boards(State(state): State<BrowserState>) -> Result<Json<Vec<taskitty_model::Board>>, (StatusCode, String)> {
    state.db.with_conn(|conn| query::list_boards(conn)).map(Json).map_err(db_error)
}

/// Workspace members for browser preview (`@` mention completion, card 306).
async fn browser_members(State(state): State<BrowserState>) -> Result<Json<Vec<taskitty_model::Member>>, (StatusCode, String)> {
    state.db.with_conn(|conn| mutate::list_members(conn)).map(Json).map_err(db_error)
}

async fn browser_board_lists(State(state): State<BrowserState>, Path(id): Path<i64>) -> Result<Json<taskitty_model::Board>, (StatusCode, String)> {
    state.db.with_conn(|conn| query::board_lists(conn, id)).map(Json).map_err(db_error)
}

#[derive(serde::Deserialize)]
struct PageQuery {
    offset: i64,
    limit: i64,
    /// Optional JSON-encoded `PageFilter` (board filter / column search).
    #[serde(default)]
    filter: Option<String>,
}

async fn browser_list_page(State(state): State<BrowserState>, Path(id): Path<i64>, Query(page): Query<PageQuery>) -> Result<Json<taskitty_model::List>, (StatusCode, String)> {
    let filter: Option<taskitty_model::PageFilter> = match page.filter.as_deref().filter(|raw| !raw.is_empty()) {
        Some(raw) => Some(serde_json::from_str(raw).map_err(|e| (StatusCode::BAD_REQUEST, format!("bad filter: {e}")))?),
        None => None,
    };
    let now_iso = taskitty_lib::db::now_utc();
    state.db.with_conn(|conn| query::list_page_filtered(conn, id, page.offset, page.limit, filter.as_ref(), &now_iso)).map(Json).map_err(db_error)
}

async fn browser_task(State(state): State<BrowserState>, Path(id): Path<i64>) -> Result<Json<taskitty_model::Task>, (StatusCode, String)> {
    // A missing card is a client-visible "not found" (hover previews rely on
    // this), not a server fault — answer 404 instead of the generic 500.
    match state.db.with_conn(|conn| query::task_detail(conn, id)) {
        Ok(task) => Ok(Json(task)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Err((StatusCode::NOT_FOUND, format!("task {id} not found"))),
        Err(error) => Err(db_error(error)),
    }
}

/// Cover BLOBs are intentionally fetched separately from paged task rows so
/// browser scrolling retains the same bounded lazy-asset behavior as desktop.
async fn browser_card_cover(State(state): State<BrowserState>, Path(id): Path<i64>) -> Result<Json<Option<taskitty_model::Attachment>>, (StatusCode, String)> {
    state.db.with_conn(|conn| query::card_cover(conn, id)).map(Json).map_err(db_error)
}

/// Comment id → owning card id (Ctrl+G "Go to" comment targets in browser mode).
async fn browser_comment_task(State(state): State<BrowserState>, Path(id): Path<i64>) -> Result<Json<i64>, (StatusCode, String)> {
    match state.db.with_conn(|conn| query::find_task_for_comment(conn, id)) {
        Ok(task_id) => Ok(Json(task_id)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Err((StatusCode::NOT_FOUND, format!("comment {id} not found"))),
        Err(error) => Err(db_error(error)),
    }
}

/// Query params of GET /browser-api/calendar-tasks — mirrors the desktop
/// `calendar_tasks` Tauri command so calendar views work in browser preview.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct CalendarQuery {
    from: String,
    to: String,
    #[serde(default)] board_ids: Option<String>,
    #[serde(default)] tag_ids: Option<String>,
    #[serde(default)] member_ids: Option<String>,
}

/// Comma-separated id list ("", "3", "1,2") → ids; malformed entries dropped.
fn parse_id_list(raw: &Option<String>) -> Vec<i64> {
    raw.as_deref().unwrap_or_default()
        .split(',')
        .filter_map(|part| part.trim().parse::<i64>().ok())
        .collect()
}

async fn browser_calendar_tasks(State(state): State<BrowserState>, Query(q): Query<CalendarQuery>) -> Result<Json<Vec<taskitty_model::CalendarTask>>, (StatusCode, String)> {
    state.db.with_conn(|conn| query::calendar_tasks(conn, &q.from, &q.to, &parse_id_list(&q.board_ids), &parse_id_list(&q.tag_ids), &parse_id_list(&q.member_ids))).map(Json).map_err(db_error)
}

/// Workspace-wide tag options for the calendar scope filters (mirrors `list_all_tags`).
async fn browser_all_tags(State(state): State<BrowserState>) -> Result<Json<Vec<taskitty_model::Tag>>, (StatusCode, String)> {
    state.db.with_conn(|conn| query::list_all_tags(conn)).map(Json).map_err(db_error)
}

/// Report rows for the Progress Reporter view — mirrors the desktop
/// `get_report_tasks` Tauri command so browser preview can render reports (card 146).
async fn browser_report_tasks(State(state): State<BrowserState>) -> Result<Json<Vec<taskitty_model::ReportTask>>, (StatusCode, String)> {
    state.db.with_conn(|conn| query::get_report_tasks(conn)).map(Json).map_err(db_error)
}


fn browser_write_origin(headers: &HeaderMap) -> Result<(), (StatusCode, String)> {
    match headers.get(ORIGIN).and_then(|value| value.to_str().ok()) {
        Some("http://127.0.0.1:3000") | Some("http://localhost:3000") => Ok(()),
        _ => Err((StatusCode::FORBIDDEN, "browser writes require the local Taskitty page origin".into())),
    }
}

#[derive(serde::Deserialize)] struct NewBoard { name: String, description: Option<String> }
#[derive(serde::Deserialize)] struct NewList { board_id: i64, name: String }
#[derive(serde::Deserialize)] struct NewTask { list_id: i64, name: String }
#[derive(serde::Deserialize)] struct NewGroup { name: String, parent_id: Option<i64> }
#[derive(serde::Deserialize)] struct MoveGroupBody { parent_id: Option<i64> }
#[derive(serde::Deserialize)] struct RenameGroupBody { name: String }
/// Body of POST /browser-api/workspace-groups/{id}/style. Each field is tri-state:
/// absent/null leaves that field untouched, an empty string clears it.
#[derive(serde::Deserialize)] struct SetGroupStyleBody { icon: Option<String>, color: Option<String> }
#[derive(serde::Deserialize)] struct AssignGroupBody { path: String, group_id: Option<i64> }
/// Body of POST /browser-api/boards/{id}/export-markdown — same fields as the desktop `export_markdown` command.
#[derive(serde::Deserialize)] struct ExportBody { scope: taskitty_model::ExportScope, #[serde(default = "default_export_format")] format: taskitty_model::ExportFormat, list_id: Option<i64>, task_id: Option<i64>, filter: Option<taskitty_model::CardFilter> }

fn default_export_format() -> taskitty_model::ExportFormat {
    // Browser-mode board exports default to one file per list (card 132).
    taskitty_model::ExportFormat::Lists
}

/// Native Markdown export for browser mode (reads the full DB graph, so it is
/// not limited by lazy-loaded UI state). Read-only; no origin check needed.
async fn browser_export_markdown(State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<ExportBody>) -> Result<Json<Value>, (StatusCode, String)> {
    let filter = body.filter.unwrap_or_default();
    state.db.with_conn(|conn| query::markdown_export(conn, id, body.scope, body.format, body.list_id, body.task_id, &filter))
        .map(|files| {
            let items: Vec<Value> = files.into_iter().map(|(filename, markdown)| json!({ "filename": filename, "markdown": markdown })).collect();
            Json(json!({ "board_id": id, "scope": body.scope.to_string(), "format": body.format.to_string(), "files": items }))
        })
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn browser_create_board(headers: HeaderMap, State(state): State<BrowserState>, Json(body): Json<NewBoard>) -> Result<Json<i64>, (StatusCode, String)> {
    browser_write_origin(&headers)?; if body.name.trim().is_empty() { return Err((StatusCode::BAD_REQUEST, "board name is required".into())); }
    state.db.with_conn(|conn| mutate::create_board(conn, &body.name, body.description.as_deref())).map(Json).map_err(db_error)
}
async fn browser_create_list(headers: HeaderMap, State(state): State<BrowserState>, Json(body): Json<NewList>) -> Result<Json<i64>, (StatusCode, String)> {
    browser_write_origin(&headers)?; if body.name.trim().is_empty() { return Err((StatusCode::BAD_REQUEST, "list name is required".into())); }
    state.db.with_conn(|conn| mutate::add_list(conn, body.board_id, &body.name)).map(Json).map_err(db_error)
}
async fn browser_create_task(headers: HeaderMap, State(state): State<BrowserState>, Json(body): Json<NewTask>) -> Result<Json<i64>, (StatusCode, String)> {
    browser_write_origin(&headers)?; if body.name.trim().is_empty() { return Err((StatusCode::BAD_REQUEST, "task name is required".into())); }
    state.db.with_conn(|conn| mutate::add_task(conn, body.list_id, &body.name)).map(Json).map_err(db_error)
}

/// Body of POST /browser-api/boards/{id}/move - same fields as the desktop move_board command.
#[derive(serde::Deserialize)] struct MoveBoardBody { before_board_id: Option<i64> }

async fn browser_move_board(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<MoveBoardBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::move_board(conn, id, body.before_board_id)).map(|_| Json(json!(null))).map_err(db_error)
}

/// Body of POST /browser-api/boards/{id}/auto-assign-tags - the per-board auto tag
/// assignment toggle (card 121), mirroring the desktop save_board_auto_assign_tags command.
#[derive(serde::Deserialize)] struct AutoAssignBody { enabled: bool }

async fn browser_board_auto_assign_tags(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<AutoAssignBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::set_board_auto_assign_tags(conn, id, body.enabled)).map(|_| Json(json!(null))).map_err(db_error)
}

/// Body of POST /browser-api/boards/{id}/color-cards-by-first-tag - the per-board "color cards by first tag" toggle (card 191), mirroring the desktop save_board_color_cards_by_first_tag command.
async fn browser_board_color_cards_by_first_tag(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<AutoAssignBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::set_board_color_cards_by_first_tag(conn, id, body.enabled)).map(|_| Json(json!(null))).map_err(db_error)
}

/// Body of POST /browser-api/tasks/{id}/tags - assigns a tag to a card (card 121 auto-
/// assignment needs this in browser mode, where quick add works but Tauri IPC does not).
// --- Milestones (browser mode; mirrors the desktop milestone commands) ---------------

/// Every milestone category with its milestones and linked-task counts.
async fn browser_milestones(State(state): State<BrowserState>) -> Result<Json<Vec<taskitty_model::MilestoneCategory>>, (StatusCode, String)> {
    state.db.with_conn(|conn| query::load_milestones(conn)).map(Json).map_err(db_error)
}

/// Flips a milestone's done flag; returns the new state.
async fn browser_toggle_milestone_done(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::toggle_milestone_done(conn, id)).map(|done| Json(json!(done))).map_err(db_error)
}

#[derive(serde::Deserialize)] struct MilestoneCategoryBody { name: String }
#[derive(serde::Deserialize)] struct NewMilestoneBody { category_id: i64, name: String }

/// Creates a milestone category; returns its id.
async fn browser_add_milestone_category(headers: HeaderMap, State(state): State<BrowserState>, Json(body): Json<MilestoneCategoryBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    let name = body.name.trim();
    if name.is_empty() { return Err((StatusCode::BAD_REQUEST, "name is required".into())); }
    state.db.with_conn(|conn| mutate::add_milestone_category(conn, name)).map(|id| Json(json!(id))).map_err(db_error)
}

/// Creates a milestone in a category; returns its id.
async fn browser_add_milestone(headers: HeaderMap, State(state): State<BrowserState>, Json(body): Json<NewMilestoneBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    let name = body.name.trim();
    if name.is_empty() { return Err((StatusCode::BAD_REQUEST, "name is required".into())); }
    state.db.with_conn(|conn| mutate::add_milestone(conn, body.category_id, name)).map(|id| Json(json!(id))).map_err(db_error)
}

#[derive(serde::Deserialize)] struct TaskMilestoneBody { milestone_id: i64 }

/// Links a task to a milestone (the task editor's milestone picker).
async fn browser_link_task_milestone(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<TaskMilestoneBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::link_card_to_milestone(conn, id, body.milestone_id)).map(|_| Json(json!(null))).map_err(db_error)
}

/// Unlinks a task from a milestone.
async fn browser_unlink_task_milestone(headers: HeaderMap, State(state): State<BrowserState>, Path((id, milestone_id)): Path<(i64, i64)>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::unlink_card_from_milestone(conn, id, milestone_id)).map(|_| Json(json!(null))).map_err(db_error)
}

#[derive(serde::Deserialize)] struct TagTaskBody { tag_id: i64 }

async fn browser_tag_task(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<TagTaskBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::add_tag_to_card(conn, id, body.tag_id)).map(|_| Json(json!(null))).map_err(db_error)
}

/// Soft-deletes a card — mirrors the desktop `delete_task` command and the v1
/// API's DELETE /v1/tasks/{id}. Needed in browser mode where Tauri IPC is absent.
async fn browser_delete_task(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::delete_task(conn, id)).map(|_| Json(json!(null))).map_err(db_error)
}

/// Body of PUT /browser-api/tasks/{id} — the full Task JSON from the frontend's
/// `save_task` (scalar fields are persisted; nested join data is ignored by the
/// backend). Mirrors the desktop `save_task` command for browser mode.
async fn browser_save_task(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<taskitty_model::Task>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    if body.id != id { return Err((StatusCode::BAD_REQUEST, "task id in path does not match task payload".into())); }
    state.db.with_conn(|conn| mutate::save_task(conn, &body)).map(|_| Json(json!(null))).map_err(db_error)
}

/// Body of POST /browser-api/tasks/{id}/date. Mirrors the desktop
/// `set_card_date` command used by calendar drag-rescheduling without replacing
/// unrelated fields that might have been edited concurrently.
#[derive(serde::Deserialize)] struct SetTaskDateBody { field: String, value: String }

async fn browser_set_task_date(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<SetTaskDateBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    if body.field != "start" && body.field != "due" {
        return Err((StatusCode::BAD_REQUEST, format!("unknown date field {}", body.field)));
    }
    state.db.with_conn(|conn| {
        let mut task = query::task_detail(conn, id)?;
        if body.field == "start" {
            task.has_start_date = !body.value.is_empty();
            task.start_datetime = (!body.value.is_empty()).then_some(body.value);
        } else {
            task.has_due_date = !body.value.is_empty();
            task.due_datetime = (!body.value.is_empty()).then_some(body.value);
        }
        mutate::save_task(conn, &task)
    }).map(|_| Json(json!(null))).map_err(db_error)
}

/// Body of POST /browser-api/tasks/{id}/hidden — toggles the card's board
/// visibility, mirroring the desktop `set_task_hidden` command.
#[derive(serde::Deserialize)] struct HiddenTaskBody { hidden: bool }

async fn browser_set_task_hidden(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<HiddenTaskBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::set_task_hidden(conn, id, body.hidden)).map(|_| Json(json!(null))).map_err(db_error)
}

/// Body of POST /browser-api/lists/{id}/color — sets the list's custom top border
/// color (card 149), mirroring the desktop `set_list_color` command.
#[derive(serde::Deserialize)] struct ListColorBody { has_color: bool, color: Option<String> }

async fn browser_set_list_color(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<ListColorBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::set_list_color(conn, id, body.has_color, body.color.as_deref())).map(|_| Json(json!(null))).map_err(db_error)
}

/// Body of POST /browser-api/lists/{id}/rename — renames a list (card 185),
/// mirroring the desktop `rename_list` command.
#[derive(serde::Deserialize)] struct RenameListBody { name: String }

async fn browser_rename_list(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<RenameListBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?; if body.name.trim().is_empty() { return Err((StatusCode::BAD_REQUEST, "list name is required".into())); }
    state.db.with_conn(|conn| mutate::rename_list(conn, id, &body.name)).map(|_| Json(json!(null))).map_err(db_error)
}

/// Body of POST /browser-api/boards/{id}/rename — renames a board (card 186),
/// mirroring the desktop `rename_board` command.
#[derive(serde::Deserialize)] struct RenameBoardBody { name: String }

async fn browser_rename_board(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<RenameBoardBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?; if body.name.trim().is_empty() { return Err((StatusCode::BAD_REQUEST, "board name is required".into())); }
    state.db.with_conn(|conn| mutate::rename_board(conn, id, &body.name)).map(|_| Json(json!(null))).map_err(db_error)
}

/// DELETE /browser-api/lists/{id} — removes the list and (via FK cascade) its
/// tasks, mirroring the desktop `remove_list` command. Needed in browser mode
/// where Tauri IPC is absent.
async fn browser_remove_list(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::remove_list(conn, id)).map(|_| Json(json!(null))).map_err(db_error)
}

/// Body of POST /browser-api/lists/{id}/hidden — toggles the list's board
/// visibility, mirroring the desktop `set_list_hidden` command.
#[derive(serde::Deserialize)] struct HiddenListBody { hidden: bool }

async fn browser_set_list_hidden(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<HiddenListBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::set_list_hidden(conn, id, body.hidden)).map(|_| Json(json!(null))).map_err(db_error)
}

/// Body of POST /browser-api/lists/{id}/move-all-tasks — moves every task from the
/// path list into `to_list_id`, mirroring the desktop `move_all_tasks` command.
/// Answers the moved count (the UI shows "Moved N tasks").
#[derive(serde::Deserialize)] struct MoveAllTasksBody { to_list_id: i64 }

async fn browser_move_all_tasks(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<MoveAllTasksBody>) -> Result<Json<usize>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::move_all_tasks(conn, id, body.to_list_id)).map(Json).map_err(db_error)
}

// --- Workspace notes -----------------------------------------------------------

/// GET /browser-api/notes — mirrors the desktop `list_notes` command so browser
/// mode can render the Notes view (newest first). Read-only.
async fn browser_list_notes(State(state): State<BrowserState>) -> Result<Json<Vec<Note>>, (StatusCode, String)> {
    state.db.with_conn(|conn| query::list_notes(conn)).map(Json).map_err(db_error)
}

/// Body of POST /browser-api/notes — mirrors the desktop `create_note` command.
#[derive(serde::Deserialize)] struct CreateNoteBody { title: String, content: Option<String> }

async fn browser_create_note(headers: HeaderMap, State(state): State<BrowserState>, Json(body): Json<CreateNoteBody>) -> Result<Json<i64>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::create_note(conn, &body.title, body.content.as_deref())).map(Json).map_err(db_error)
}

/// Body of PUT /browser-api/notes/{id} — mirrors the desktop `save_note` command.
#[derive(serde::Deserialize)] struct SaveNoteBody { title: String, content: Option<String> }

async fn browser_save_note(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(body): Json<SaveNoteBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::save_note(conn, id, &body.title, body.content.as_deref())).map(|_| Json(json!(null))).map_err(db_error)
}

/// DELETE /browser-api/notes/{id} — mirrors the desktop `remove_note` command.
async fn browser_remove_note(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::remove_note(conn, id)).map(|_| Json(json!(null))).map_err(db_error)
}

// --- Mind map thoughts (card 310) ------------------------------------------------

/// GET /browser-api/mindmap — mirrors the desktop `list_mindmap_thoughts` command.
async fn browser_list_thoughts(State(state): State<BrowserState>) -> Result<Json<Vec<taskitty_model::MindMapThought>>, (StatusCode, String)> {
    state.db.with_conn(|conn| query::list_mindmap_thoughts(conn)).map(Json).map_err(db_error)
}

#[derive(serde::Deserialize)] struct CreateThoughtBody { title: String, body: Option<String>, x: f64, y: f64 }

async fn browser_create_thought(headers: HeaderMap, State(state): State<BrowserState>, Json(b): Json<CreateThoughtBody>) -> Result<Json<i64>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::create_mindmap_thought(conn, &b.title, b.body.as_deref(), b.x, b.y)).map(Json).map_err(db_error)
}

#[derive(serde::Deserialize)] struct SaveThoughtBody { title: String, body: Option<String>, parent_id: Option<i64>, x: f64, y: f64 }

async fn browser_save_thought(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>, Json(b): Json<SaveThoughtBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::save_mindmap_thought(conn, id, &b.title, b.body.as_deref(), b.parent_id, b.x, b.y)).map(|_| Json(json!(null))).map_err(db_error)
}

async fn browser_remove_thought(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::remove_mindmap_thought(conn, id)).map(|_| Json(json!(null))).map_err(db_error)
}

// --- Flow chart ------------------------------------------------------------------

/// GET /browser-api/flowchart — mirrors the desktop `load_flow_chart` command, so
/// browser preview shows the workspace's document instead of the demo.
async fn browser_load_flow_chart(State(state): State<BrowserState>) -> Result<Json<Option<taskitty_model::FlowChart>>, (StatusCode, String)> {
    state.db.with_conn(|conn| query::load_flow_chart(conn)).map(Json).map_err(db_error)
}

#[derive(serde::Deserialize)] struct SaveFlowChartBody { title: String, document: Option<String> }

/// PUT /browser-api/flowchart — mirrors the desktop `save_flow_chart` command.
async fn browser_save_flow_chart(headers: HeaderMap, State(state): State<BrowserState>, Json(b): Json<SaveFlowChartBody>) -> Result<Json<i64>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| mutate::save_flow_chart(conn, &b.title, b.document.as_deref())).map(Json).map_err(db_error)
}

// --- Connections graph and task links (task #341) ---------------------------------

/// POST /browser-api/graph — mirrors the desktop `load_connection_graph` command (read-only).
async fn browser_graph(State(state): State<BrowserState>, Json(filter): Json<taskitty_model::GraphFilter>) -> Result<Json<taskitty_model::ConnectionGraph>, (StatusCode, String)> {
    state.db.with_conn(|conn| graph::build_graph(conn, &filter)).map(Json).map_err(db_error)
}

/// GET /browser-api/tasks/{id}/links — mirrors `list_task_links`.
async fn browser_task_links(State(state): State<BrowserState>, Path(id): Path<i64>) -> Result<Json<Vec<taskitty_model::TaskLink>>, (StatusCode, String)> {
    state.db.with_conn(|conn| links::list_task_links(conn, id)).map(Json).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

/// GET /browser-api/tasks/{id}/mentions — mirrors `task_mentions`.
async fn browser_task_mentions(State(state): State<BrowserState>, Path(id): Path<i64>) -> Result<Json<taskitty_model::TaskMentions>, (StatusCode, String)> {
    state.db.with_conn(|conn| graph::task_mentions(conn, id)).map(Json).map_err(db_error)
}

#[derive(serde::Deserialize)] struct AddLinkBody { from_id: i64, to_id: i64, kind: taskitty_model::TaskLinkKind }

/// POST /browser-api/links — mirrors `add_task_link`; a refused link is a 400 with the rule's message.
async fn browser_add_link(headers: HeaderMap, State(state): State<BrowserState>, Json(b): Json<AddLinkBody>) -> Result<Json<i64>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| links::add_task_link(conn, b.from_id, b.to_id, b.kind)).map(Json).map_err(|e| (StatusCode::BAD_REQUEST, e))
}

/// DELETE /browser-api/links/{id} — mirrors `remove_task_link`.
async fn browser_remove_link(headers: HeaderMap, State(state): State<BrowserState>, Path(id): Path<i64>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    state.db.with_conn(|conn| links::remove_task_link(conn, id)).map(|_| Json(json!(null))).map_err(|e| (StatusCode::NOT_FOUND, e))
}

/// GET /browser-api/workspaces — mirrors the desktop `list_workspaces` command so
/// browser mode can resolve #tk:workspace: refs and show the known-workspaces list.
/// Read-only against the global registry (workspaces.json); no origin check needed.
async fn browser_workspaces() -> Result<Json<Vec<workspace::WorkspaceEntry>>, (StatusCode, String)> {
    let reg = workspace::Registry::load(&workspace::registry_file());
    let active_path: std::path::PathBuf = reg.active.clone().map(Into::into).unwrap_or_else(workspace::default_db_path);
    Ok(Json(reg.workspaces.iter().map(|p| workspace::entry_for(&reg, p, &active_path)).collect()))
}

/// GET /browser-api/workspace-groups — mirrors the desktop `list_workspace_groups`
/// command (registry order = display order). Read-only.
async fn browser_workspace_groups() -> Result<Json<Vec<workspace::WorkspaceGroup>>, (StatusCode, String)> {
    Ok(Json(workspace::Registry::load(&workspace::registry_file()).groups))
}

/// POST /browser-api/workspace-groups — mirrors the desktop `create_workspace_group`
/// command. `parent_id` null = top-level folder.
async fn browser_create_workspace_group(headers: HeaderMap, Json(body): Json<NewGroup>) -> Result<Json<workspace::WorkspaceGroup>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    let file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&file);
    let group = workspace::create_group(&mut reg, &body.name, body.parent_id).map_err(reg_error)?;
    reg.save(&file).map_err(reg_error)?;
    Ok(Json(group))
}

/// POST /browser-api/workspace-groups/{id}/move — mirrors the desktop `move_workspace_group`
/// command. `parent_id` null = top-level. Rejects moving a group under itself or a
/// descendant (cycle).
async fn browser_move_workspace_group(headers: HeaderMap, Path(id): Path<i64>, Json(body): Json<MoveGroupBody>) -> Result<Json<workspace::WorkspaceGroup>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    let file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&file);
    let group = workspace::move_group(&mut reg, id, body.parent_id).map_err(reg_error)?;
    reg.save(&file).map_err(reg_error)?;
    Ok(Json(group))
}

/// POST /browser-api/workspace-groups/{id}/rename — mirrors the desktop `rename_workspace_group`
/// command.
async fn browser_rename_workspace_group(headers: HeaderMap, Path(id): Path<i64>, Json(body): Json<RenameGroupBody>) -> Result<Json<workspace::WorkspaceGroup>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    let file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&file);
    let group = workspace::rename_group(&mut reg, id, &body.name).map_err(reg_error)?;
    reg.save(&file).map_err(reg_error)?;
    Ok(Json(group))
}

/// POST /browser-api/workspace-groups/{id}/style — mirrors the desktop
/// `set_workspace_group_style` command. Each field is tri-state: absent/null
/// leaves that field untouched, an empty string clears it (icon = short
/// text/emoji, color = `#rrggbb`).
async fn browser_set_workspace_group_style(headers: HeaderMap, Path(id): Path<i64>, Json(body): Json<SetGroupStyleBody>) -> Result<Json<workspace::WorkspaceGroup>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    let file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&file);
    let group = workspace::set_group_style(&mut reg, id, body.icon.as_deref(), body.color.as_deref()).map_err(reg_error)?;
    reg.save(&file).map_err(reg_error)?;
    Ok(Json(group))
}

/// DELETE /browser-api/workspace-groups/{id} — mirrors the desktop `delete_workspace_group`
/// command. The group's workspaces become ungrouped but stay registered.
async fn browser_delete_workspace_group(headers: HeaderMap, Path(id): Path<i64>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    let file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&file);
    workspace::delete_group(&mut reg, id).map_err(reg_error)?;
    reg.save(&file).map_err(reg_error)?;
    Ok(Json(json!(null)))
}

/// POST /browser-api/workspace-groups/assign — mirrors the desktop `assign_workspace_to_group`
/// command. `group_id` null = ungrouped.
async fn browser_assign_workspace_to_group(headers: HeaderMap, Json(body): Json<AssignGroupBody>) -> Result<Json<Value>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    let file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&file);
    workspace::assign_workspace(&mut reg, &body.path, body.group_id).map_err(reg_error)?;
    reg.save(&file).map_err(reg_error)?;
    Ok(Json(json!(null)))
}

/// Body of POST /browser-api/workspaces/favorite.
#[derive(serde::Deserialize)] struct FavoriteWorkspaceBody { path: String }

/// POST /browser-api/workspaces/favorite — mirrors the desktop `toggle_workspace_favorite`
/// command: toggles the star/pin flag of a registered workspace and returns its updated entry.
async fn browser_toggle_workspace_favorite(headers: HeaderMap, Json(body): Json<FavoriteWorkspaceBody>) -> Result<Json<workspace::WorkspaceEntry>, (StatusCode, String)> {
    browser_write_origin(&headers)?;
    let file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&file);
    workspace::toggle_favorite(&mut reg, &body.path).map_err(reg_error)?;
    reg.save(&file).map_err(reg_error)?;
    let active_path: std::path::PathBuf = reg.active.clone().map(Into::into).unwrap_or_else(workspace::default_db_path);
    let key = workspace::canonical_path(&reg, &body.path)
        .ok_or((StatusCode::NOT_FOUND, "workspace is not registered".to_string()))?;
    Ok(Json(workspace::entry_for(&reg, &key, &active_path)))
}

/// Resolve Trunk's output from this crate's manifest path rather than the
/// process working directory. `cargo run -p server` runs from the workspace
/// root, where a literal `../frontend/dist` pointed outside this repository
/// and caused every browser request to return 404.
fn site_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../frontend/dist")
}

#[tokio::main]
async fn main() {
    simple_logger::init().expect("log init failed; is RUST_LOG set?");
    // ServeDir falls back to index.html for "/" automatically and serves the
    // whole built site (wasm, css, assets) from target/site.
    let site_root = site_root();
    log::info!("serving Taskitty browser bundle from {}", site_root.display());
    let db = Arc::new(active_db().expect("could not open active Taskitty workspace"));
    let app = Router::new()
        .route("/browser-api/boards", get(browser_boards))
        .route("/browser-api/members", get(browser_members))
        .route("/browser-api/boards/{id}/lists", get(browser_board_lists))
        .route("/browser-api/lists/{id}/page", get(browser_list_page))
        .route("/browser-api/tasks/{id}", get(browser_task))
        .route("/browser-api/tasks/{id}/cover", get(browser_card_cover))
        .route("/browser-api/comments/{id}/task", get(browser_comment_task))
        .route("/browser-api/calendar-tasks", get(browser_calendar_tasks))
        .route("/browser-api/report-tasks", get(browser_report_tasks))
        .route("/browser-api/tags", get(browser_all_tags))
        .route("/browser-api/workspaces", get(browser_workspaces))
        .route("/browser-api/workspace-groups", get(browser_workspace_groups))
        .route("/browser-api/workspace-groups", post(browser_create_workspace_group))
        .route("/browser-api/workspace-groups/{id}/move", post(browser_move_workspace_group))
        .route("/browser-api/workspace-groups/{id}/rename", post(browser_rename_workspace_group))
        .route("/browser-api/workspace-groups/{id}/style", post(browser_set_workspace_group_style))
        .route("/browser-api/workspace-groups/{id}", delete(browser_delete_workspace_group))
        .route("/browser-api/workspace-groups/assign", post(browser_assign_workspace_to_group))
        .route("/browser-api/workspaces/favorite", post(browser_toggle_workspace_favorite))


        .route("/browser-api/boards", post(browser_create_board))
        .route("/browser-api/lists", post(browser_create_list))
        .route("/browser-api/tasks", post(browser_create_task))
        .route("/browser-api/boards/{id}/export-markdown", post(browser_export_markdown))
        .route("/browser-api/boards/{id}/move", post(browser_move_board))
        .route("/browser-api/boards/{id}/auto-assign-tags", post(browser_board_auto_assign_tags))
.route("/browser-api/boards/{id}/color-cards-by-first-tag", post(browser_board_color_cards_by_first_tag))
        .route("/browser-api/tasks/{id}/tags", post(browser_tag_task))
        .route("/browser-api/milestones", get(browser_milestones).post(browser_add_milestone))
        .route("/browser-api/milestone-categories", post(browser_add_milestone_category))
        .route("/browser-api/milestones/{id}/toggle-done", post(browser_toggle_milestone_done))
        .route("/browser-api/tasks/{id}/milestones", post(browser_link_task_milestone))
        .route("/browser-api/tasks/{id}/milestones/{milestone_id}", delete(browser_unlink_task_milestone))
        .route("/browser-api/tasks/{id}", delete(browser_delete_task))
        .route("/browser-api/tasks/{id}", put(browser_save_task))
        .route("/browser-api/tasks/{id}/date", post(browser_set_task_date))
        .route("/browser-api/tasks/{id}/hidden", post(browser_set_task_hidden))
        .route("/browser-api/lists/{id}/color", post(browser_set_list_color))
        .route("/browser-api/lists/{id}/rename", post(browser_rename_list))
        .route("/browser-api/boards/{id}/rename", post(browser_rename_board))
        .route("/browser-api/lists/{id}", delete(browser_remove_list))
        .route("/browser-api/lists/{id}/hidden", post(browser_set_list_hidden))
        .route("/browser-api/lists/{id}/move-all-tasks", post(browser_move_all_tasks))
        .route("/browser-api/notes", get(browser_list_notes))
        .route("/browser-api/notes", post(browser_create_note))
        .route("/browser-api/notes/{id}", put(browser_save_note))
        .route("/browser-api/notes/{id}", delete(browser_remove_note))
        .route("/browser-api/mindmap", get(browser_list_thoughts))
        .route("/browser-api/mindmap", post(browser_create_thought))
        .route("/browser-api/mindmap/{id}", put(browser_save_thought))
        .route("/browser-api/mindmap/{id}", delete(browser_remove_thought))
        .route("/browser-api/flowchart", get(browser_load_flow_chart).put(browser_save_flow_chart))
        .route("/browser-api/graph", post(browser_graph))
        .route("/browser-api/tasks/{id}/links", get(browser_task_links))
        .route("/browser-api/tasks/{id}/mentions", get(browser_task_mentions))
        .route("/browser-api/links", post(browser_add_link))
        .route("/browser-api/links/{id}", delete(browser_remove_link))
        .with_state(BrowserState { db })
        // Browser deep links such as `/task=262` are client-side routes. Serve
        // the SPA entry point when no static asset matched so Leptos can resolve
        // the task after it loads; API routes above remain explicit.
        .fallback_service(
            ServeDir::new(&site_root)
                .not_found_service(ServeFile::new(site_root.join("index.html"))),
        );

    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], 3000));
    log::info!("Taskitty dev server: http://{addr}");
    axum::serve(
        tokio::net::TcpListener::bind(addr).await.expect("port 3000 in use"),
        app,
    )
    .await
    .expect("server crashed");
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn test_db() -> AppDb {
        let path = std::env::temp_dir().join(format!("taskitty-server-date-{}-{}.sqlite", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let _ = std::fs::remove_file(&path);
        AppDb::open(&path).unwrap()
    }

    fn local_headers() -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(ORIGIN, HeaderValue::from_static("http://127.0.0.1:3000"));
        headers
    }

    #[tokio::test]
    async fn browser_date_endpoint_updates_only_the_requested_date_field() {
        let db = Arc::new(test_db());
        let board_id = db.with_conn(|conn| mutate::create_board(conn, "Calendar", None)).unwrap();
        let list_id = db.with_conn(|conn| mutate::add_list(conn, board_id, "Doing")).unwrap();
        let task_id = db.with_conn(|conn| mutate::add_task(conn, list_id, "Move me")).unwrap();
        let state = BrowserState { db: db.clone() };

        let _ = browser_set_task_date(
            local_headers(),
            State(state.clone()),
            Path(task_id),
            Json(SetTaskDateBody { field: "due".into(), value: "2026-09-30T09:00:00.000Z".into() }),
        )
        .await
        .unwrap();

        let task = db.with_conn(|conn| query::task_detail(conn, task_id)).unwrap();
        assert!(task.has_due_date);
        assert_eq!(task.due_datetime.as_deref(), Some("2026-09-30T09:00:00.000Z"));
        assert!(!task.has_start_date);
        assert!(task.start_datetime.is_none());

        let invalid = browser_set_task_date(
            local_headers(),
            State(state),
            Path(task_id),
            Json(SetTaskDateBody { field: "released".into(), value: "2026-09-30T09:00:00.000Z".into() }),
        )
        .await
        .unwrap_err();
        assert_eq!(invalid.0, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn browser_link_and_graph_endpoints() {
        let db = Arc::new(test_db());
        let board_id = db.with_conn(|conn| mutate::create_board(conn, "Graph", None)).unwrap();
        let list_id = db.with_conn(|conn| mutate::add_list(conn, board_id, "Todo")).unwrap();
        let a = db.with_conn(|conn| mutate::add_task(conn, list_id, "A")).unwrap();
        let b = db.with_conn(|conn| mutate::add_task(conn, list_id, "B")).unwrap();
        db.with_conn(|conn| mutate::add_comment(conn, b, &format!("see #tk:task:{a}"))).unwrap();
        let state = BrowserState { db: db.clone() };

        let Json(link_id) = browser_add_link(local_headers(), State(state.clone()), Json(AddLinkBody { from_id: a, to_id: b, kind: taskitty_model::TaskLinkKind::Blocks }))
            .await
            .unwrap();
        let refused = browser_add_link(local_headers(), State(state.clone()), Json(AddLinkBody { from_id: b, to_id: a, kind: taskitty_model::TaskLinkKind::Blocks }))
            .await
            .unwrap_err();
        assert_eq!(refused, (StatusCode::BAD_REQUEST, "that link would create a loop".to_string()));
        let no_origin = browser_add_link(HeaderMap::new(), State(state.clone()), Json(AddLinkBody { from_id: a, to_id: b, kind: taskitty_model::TaskLinkKind::Related }))
            .await
            .unwrap_err();
        assert_eq!(no_origin.0, StatusCode::FORBIDDEN);

        let Json(links) = browser_task_links(State(state.clone()), Path(b)).await.unwrap();
        assert_eq!(links.len(), 1);
        assert!(!links[0].outgoing);
        let Json(mentions) = browser_task_mentions(State(state.clone()), Path(a)).await.unwrap();
        assert_eq!(mentions.mentioned_in[0].id, b);

        let Json(graph) = browser_graph(State(state.clone()), Json(taskitty_model::GraphFilter::default())).await.unwrap();
        assert!(graph.edges.iter().any(|e| e.kind == taskitty_model::EdgeKind::Blocks));
        assert!(graph.edges.iter().any(|e| e.kind == taskitty_model::EdgeKind::Ref));

        let _ = browser_remove_link(local_headers(), State(state.clone()), Path(link_id)).await.unwrap();
        let Json(links) = browser_task_links(State(state), Path(b)).await.unwrap();
        assert!(links.is_empty());
    }

    #[tokio::test]
    async fn browser_milestone_endpoints_link_tasks_and_follow_done() {
        let db = Arc::new(test_db());
        let board_id = db.with_conn(|conn| mutate::create_board(conn, "Milestones", None)).unwrap();
        let list_id = db.with_conn(|conn| mutate::add_list(conn, board_id, "Todo")).unwrap();
        let task = db.with_conn(|conn| mutate::add_task(conn, list_id, "Ship")).unwrap();
        let state = BrowserState { db: db.clone() };

        let Json(category) = browser_add_milestone_category(local_headers(), State(state.clone()), Json(MilestoneCategoryBody { name: "Release".into() })).await.unwrap();
        let category = category.as_i64().unwrap();
        let blank = browser_add_milestone(local_headers(), State(state.clone()), Json(NewMilestoneBody { category_id: category, name: "  ".into() })).await.unwrap_err();
        assert_eq!(blank.0, StatusCode::BAD_REQUEST);
        let Json(milestone) = browser_add_milestone(local_headers(), State(state.clone()), Json(NewMilestoneBody { category_id: category, name: "GA".into() })).await.unwrap();
        let milestone = milestone.as_i64().unwrap();

        let no_origin = browser_link_task_milestone(HeaderMap::new(), State(state.clone()), Path(task), Json(TaskMilestoneBody { milestone_id: milestone })).await.unwrap_err();
        assert_eq!(no_origin.0, StatusCode::FORBIDDEN);
        let _ = browser_link_task_milestone(local_headers(), State(state.clone()), Path(task), Json(TaskMilestoneBody { milestone_id: milestone })).await.unwrap();
        let detail = db.with_conn(|conn| query::task_detail(conn, task)).unwrap();
        assert_eq!(detail.milestones.iter().map(|m| m.id).collect::<Vec<_>>(), vec![milestone]);

        // The only linked task done -> the milestone reads as done.
        let mut done = detail.clone();
        done.done = true;
        let _ = browser_save_task(local_headers(), State(state.clone()), Path(task), Json(done)).await.unwrap();
        let Json(cats) = browser_milestones(State(state.clone())).await.unwrap();
        let ms = cats.iter().flat_map(|c| c.milestones.iter()).find(|m| m.id == milestone).unwrap();
        assert!(ms.done);
        assert_eq!((ms.task_count, ms.done_task_count), (1, 1));

        let Json(toggled) = browser_toggle_milestone_done(local_headers(), State(state.clone()), Path(milestone)).await.unwrap();
        assert_eq!(toggled, json!(false));
        let _ = browser_unlink_task_milestone(local_headers(), State(state), Path((task, milestone))).await.unwrap();
        let detail = db.with_conn(|conn| query::task_detail(conn, task)).unwrap();
        assert!(detail.milestones.is_empty());
    }
}
