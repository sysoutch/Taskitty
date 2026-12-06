//! Boards and lists: loading, paging, Markdown export, CRUD, ordering and
//! board-level settings (description, auto tags, workflow rules).

use super::*;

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

/// `list_page(listId, offset, limit, filter)` → one page of a list's tasks
/// (fully detailed). The returned list carries the authoritative total. With a
/// `filter` the backend pages only the matching cards: offsets index the
/// matches and `match_total` counts them, so a search never has to page the
/// whole list into memory to find what it is looking for.
pub async fn list_page(
    list_id: i64,
    offset: i64,
    limit: i64,
    filter: Option<&taskitty_model::PageFilter>,
) -> Result<List, String> {
    if !is_tauri() {
        let filter_param = filter
            .and_then(|f| serde_json::to_string(f).ok())
            .map(|json| format!("&filter={}", String::from(js_sys::encode_uri_component(&json))))
            .unwrap_or_default();
        return browser_get(&format!(
            "/browser-api/lists/{list_id}/page?offset={offset}&limit={limit}{filter_param}"
        ))
        .await;
    }
    let mut args = Map::new();
    args.insert("listId".into(), serde_json::json!(list_id));
    args.insert("offset".into(), serde_json::json!(offset));
    args.insert("limit".into(), serde_json::json!(limit));
    if let Some(filter) = filter {
        args.insert("filter".into(), serde_json::to_value(filter).unwrap_or_default());
    }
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

/// Moves a list, including all of its cards, to the end of another board.
pub async fn move_list_to_board(list_id: i64, board_id: i64) -> Result<(), String> {
    let mut args = Map::new();
    args.insert("listId".into(), serde_json::json!(list_id));
    args.insert("boardId".into(), serde_json::json!(board_id));
    invoke::<()>("move_list_to_board", args).await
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
