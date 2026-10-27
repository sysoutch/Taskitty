//! Cards: flags, moves, checklists, todos, comments, tags, plus the calendar
//! and report queries.

use super::*;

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
