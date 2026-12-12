//! Milestone categories, milestones and their card links.

use super::*;

// --- Milestones (Unity: UR_TkMilestonesPanel) ------------------------------------

/// `list_milestones()` → categories with nested milestones + task counts.
pub async fn list_milestones() -> Result<Vec<MilestoneCategory>, String> {
    if !is_tauri() {
        return browser_get("/browser-api/milestones").await;
    }
    invoke("list_milestones", Map::new()).await
}

/// `add_milestone_category(name)` → new category id (Unity default: "New Milestone Category").
pub async fn add_milestone_category(name: String) -> Result<i64, String> {
    if !is_tauri() {
        return browser_post("/browser-api/milestone-categories", serde_json::json!({ "name": name })).await;
    }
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
    if !is_tauri() {
        return browser_post(
            "/browser-api/milestones",
            serde_json::json!({ "category_id": category_id, "name": name }),
        )
        .await;
    }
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
    if !is_tauri() {
        return browser_post(
            &format!("/browser-api/milestones/{milestone_id}/toggle-done"),
            serde_json::json!({}),
        )
        .await;
    }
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
    if !is_tauri() {
        return browser_post::<()>(
            &format!("/browser-api/tasks/{card_id}/milestones"),
            serde_json::json!({ "milestone_id": milestone_id }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("cardId".into(), serde_json::json!(card_id));
    args.insert("milestoneId".into(), serde_json::json!(milestone_id));
    invoke::<()>("link_card_to_milestone", args).await
}

pub async fn unlink_card_from_milestone(card_id: i64, milestone_id: i64) -> Result<(), String> {
    if !is_tauri() {
        return browser_delete::<()>(&format!("/browser-api/tasks/{card_id}/milestones/{milestone_id}")).await;
    }
    let mut args = Map::new();
    args.insert("cardId".into(), serde_json::json!(card_id));
    args.insert("milestoneId".into(), serde_json::json!(milestone_id));
    invoke::<()>("unlink_card_from_milestone", args).await
}
