//! Connections graph and task links (task #341).

use super::*;
use taskitty_model::{ConnectionGraph, GraphFilter, TaskLink, TaskLinkKind, TaskMentions};

/// `load_connection_graph(filter)` → the workspace graph for the Connections view.
pub async fn load_connection_graph(filter: &GraphFilter) -> Result<ConnectionGraph, String> {
    let filter = serde_json::to_value(filter).map_err(|e| e.to_string())?;
    if !is_tauri() {
        return browser_post("/browser-api/graph", filter).await;
    }
    invoke("load_connection_graph", one("filter", filter)).await
}

/// `list_task_links(cardId)` → the task's links, seen from that task.
pub async fn list_task_links(card_id: i64) -> Result<Vec<TaskLink>, String> {
    if !is_tauri() {
        return browser_get(&format!("/browser-api/tasks/{card_id}/links")).await;
    }
    invoke("list_task_links", one("cardId", serde_json::json!(card_id))).await
}

/// `add_task_link(fromId, toId, kind)` → new link id; refused links return the rule's message.
pub async fn add_task_link(from_id: i64, to_id: i64, kind: TaskLinkKind) -> Result<i64, String> {
    if !is_tauri() {
        return browser_post("/browser-api/links", serde_json::json!({ "from_id": from_id, "to_id": to_id, "kind": kind })).await;
    }
    let mut args = one("fromId", serde_json::json!(from_id));
    args.insert("toId".into(), serde_json::json!(to_id));
    args.insert("kind".into(), serde_json::json!(kind));
    invoke("add_task_link", args).await
}

/// `remove_task_link(linkId)`.
pub async fn remove_task_link(link_id: i64) -> Result<(), String> {
    if !is_tauri() {
        return browser_delete(&format!("/browser-api/links/{link_id}")).await;
    }
    invoke("remove_task_link", one("linkId", serde_json::json!(link_id))).await
}

/// `task_mentions(cardId)` → tasks this one references and tasks referencing it.
pub async fn task_mentions(card_id: i64) -> Result<TaskMentions, String> {
    if !is_tauri() {
        return browser_get(&format!("/browser-api/tasks/{card_id}/mentions")).await;
    }
    invoke("task_mentions", one("cardId", serde_json::json!(card_id))).await
}
