//! Notes, mind-map thoughts and the flow chart.

use super::*;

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
/// Browser preview reads and writes the same row through the preview server,
/// so a document an agent drew over the API shows there too.
pub async fn load_flow_chart() -> Result<Option<FlowChart>, String> {
    if !is_tauri() {
        return browser_get("/browser-api/flowchart").await;
    }
    invoke("load_flow_chart", Map::new()).await
}
pub async fn save_flow_chart(title: String, document: Option<String>) -> Result<i64, String> {
    if !is_tauri() {
        return browser_put::<i64>("/browser-api/flowchart", serde_json::json!({ "title": title, "document": document })).await;
    }
    let mut args = one("title", Value::String(title));
    args.insert(
        "document".into(),
        document.map_or(Value::Null, Value::String),
    );
    invoke("save_flow_chart", args).await
}
