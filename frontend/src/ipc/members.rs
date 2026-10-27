//! Members: workspace roster, card/board links, profile and mentions.

use super::*;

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
