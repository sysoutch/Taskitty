//! Card and comment attachments, covers, the media library and the
//! filesystem migration.

use super::*;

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
