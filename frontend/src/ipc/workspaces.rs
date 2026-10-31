//! Workspace registry: versions, workspace list, directory scans, groups,
//! favourites and project `taskitty.json` files.

use super::*;

/// One-shot task target supplied by a `taskitty://task/<id>` desktop launch.
pub async fn take_launch_task_id() -> Result<Option<i64>, String> {
    if !is_tauri() {
        return Ok(None);
    }
    invoke("take_launch_task_id", Map::new()).await
}

/// Version stored inside the currently open workspace database.
pub async fn workspace_version() -> Result<String, String> {
    invoke("workspace_version", Map::new()).await
}

/// Description saved inside the currently open workspace database.
pub async fn workspace_description() -> Result<String, String> {
    invoke("workspace_description", Map::new()).await
}

/// Save the workspace description; empty text clears it.
pub async fn save_workspace_description(description: String) -> Result<(), String> {
    invoke::<()>("save_workspace_description", one("description", Value::String(description))).await
}

/// Bump the current workspace version through one of the three release paths.
pub async fn bump_workspace_version(kind: String) -> Result<String, String> {
    invoke("bump_workspace_version", one("kind", Value::String(kind))).await
}

/// `toggle_released(taskId)` stamps `released_datetime` when turning on.
pub async fn toggle_released(task_id: i64) -> Result<bool, String> {
    invoke("toggle_released", one("taskId", serde_json::json!(task_id))).await
}

// --- Workspaces ---------------------------------------------------------------

/// One row of the workspace list (`list_workspaces`).
#[derive(Clone, Debug, serde::Deserialize)]
pub struct WorkspaceEntry {
    /// Display label: the file name without extension.
    pub name: String,
    /// Absolute path of the database file.
    pub path: String,
    /// Stable reference alias for `#tk:workspace:<alias>` refs (never changes on rename).
    #[serde(default)]
    pub alias: String,
    /// True for the workspace currently open in this app instance.
    pub active: bool,
    /// True for the built-in default (cannot be removed).
    pub default: bool,
    /// Group id when the workspace is assigned to a named group (None = ungrouped).
    #[serde(default)]
    pub group_id: Option<i64>,
    /// True when the workspace is pinned as a favorite (star; shown first in lists).
    #[serde(default)]
    pub favorite: bool,
    /// True when this is a managed cache of an online workspace, not an
    /// independent local workspace that can be published as a new one.
    #[serde(default)]
    pub online_cache: bool,
    #[serde(default)]
    pub project_dir: Option<String>,
}

/// One named group that categorizes workspaces (`list_workspace_groups`).
/// Groups are nestable: `parent_id = None` = top-level folder, otherwise the
/// id of the parent folder.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct WorkspaceGroup {
    pub id: i64,
    pub name: String,
    /// Stable reference alias for `#tk:workspacegroup:<alias>` refs (never changes on rename).
    #[serde(default)]
    pub alias: String,
    /// The id of the parent group (folder). `None` = top-level folder.
    #[serde(default)]
    pub parent_id: Option<i64>,
    /// Optional short display icon (emoji/symbol) for the group head; `None` renders the default mark.
    #[serde(default)]
    pub icon: Option<String>,
    /// Optional `#rrggbb` color for the group head mark; `None` uses the theme accent.
    #[serde(default)]
    pub color: Option<String>,
}

/// One entry of a folder listing (`list_dir`).
#[derive(Clone, Debug, serde::Deserialize)]
pub struct DirEntry {
    pub name: String,
    /// Absolute path of the entry (use as `dirPath` to navigate into it).
    pub path: String,
    pub is_dir: bool,
}

/// Result of `list_dir`: resolved folder, its parent and sorted entries.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct DirListing {
    pub current: String,
    pub parent: Option<String>,
    pub entries: Vec<DirEntry>,
}

/// Per-folder outcome of `create_workspaces_from_dir`.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct BatchOutcome {
    /// Subfolder name the workspace was derived from.
    pub name: String,
    /// `"created"`, `"skipped"` (already registered) or `"failed"`.
    pub status: String,
    /// Failure reason for `"failed"` items; empty otherwise.
    #[serde(default)]
    pub detail: Option<String>,
}

/// `list_workspaces()` → known databases; the default is first, `active` = open now.
pub async fn list_workspaces() -> Result<Vec<WorkspaceEntry>, String> {
    if !is_tauri() {
        return browser_get("/browser-api/workspaces").await;
    }
    invoke("list_workspaces", Map::new()).await
}

/// `scan_dir_for_dbs(dirPath)` → all `.sqlite` / `.taskitty` files under the folder.
pub async fn scan_dir_for_dbs(dir_path: String) -> Result<Vec<String>, String> {
    invoke("scan_dir_for_dbs", one("dirPath", Value::String(dir_path))).await
}

/// `list_dir(dirPath)` → one level of a folder (empty path = current directory).
pub async fn list_dir(dir_path: String) -> Result<DirListing, String> {
    invoke("list_dir", one("dirPath", Value::String(dir_path))).await
}

/// `add_workspace(path)` → register an existing database (validates the schema first).
pub async fn add_workspace(path: String) -> Result<WorkspaceEntry, String> {
    invoke("add_workspace", one("path", Value::String(path))).await
}

/// `create_workspace(name)` → new empty database in the data dir.
pub async fn create_workspace(name: String) -> Result<WorkspaceEntry, String> {
    invoke("create_workspace", one("name", Value::String(name))).await
}

/// `add_postgres_workspace(url, password, name)` → connect a PostgreSQL database.
/// The password goes to the OS vault; the workspace list keeps only the URL.
pub async fn add_postgres_workspace(url: String, password: String, name: String) -> Result<WorkspaceEntry, String> {
    let mut args = Map::new();
    args.insert("url".into(), Value::String(url));
    args.insert("password".into(), Value::String(password));
    args.insert("name".into(), Value::String(name));
    invoke("add_postgres_workspace", args).await
}

/// `copy_workspace_to_postgres(source, url, password, name)` → copy a local
/// workspace into an empty PostgreSQL database, leaving the source untouched.
pub async fn copy_workspace_to_postgres(source: String, url: String, password: String, name: String) -> Result<WorkspaceEntry, String> {
    let mut args = Map::new();
    args.insert("source".into(), Value::String(source));
    args.insert("url".into(), Value::String(url));
    args.insert("password".into(), Value::String(password));
    args.insert("name".into(), Value::String(name));
    invoke("copy_workspace_to_postgres", args).await
}

/// `duplicate_workspace(path)` → independent local copy "<name> (copy)" (card 312).
pub async fn duplicate_workspace(path: String) -> Result<WorkspaceEntry, String> {
    invoke("duplicate_workspace", one("path", Value::String(path))).await
}

/// `switch_workspace(path)` → open that database as the active workspace.
pub async fn switch_workspace(path: String) -> Result<WorkspaceEntry, String> {
    invoke("switch_workspace", one("path", Value::String(path))).await
}

/// `forget_workspace(path)` → remove from the list (the file is kept on disk).
pub async fn forget_workspace(path: String) -> Result<(), String> {
    invoke::<()>("forget_workspace", one("path", Value::String(path))).await
}

/// `list_workspace_groups()` → named groups in registry order.
pub async fn list_workspace_groups() -> Result<Vec<WorkspaceGroup>, String> {
    if !is_tauri() {
        return browser_get("/browser-api/workspace-groups").await;
    }
    invoke("list_workspace_groups", Map::new()).await
}

/// `create_workspace_group(name, parentId)` → new group (empty/duplicate names
/// are rejected). `parentId` null = top-level folder.
pub async fn create_workspace_group(
    name: String,
    parent_id: Option<i64>,
) -> Result<WorkspaceGroup, String> {
    if !is_tauri() {
        return browser_post(
            "/browser-api/workspace-groups",
            serde_json::json!({ "name": name, "parent_id": parent_id }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("name".into(), Value::String(name));
    if let Some(pid) = parent_id {
        args.insert("parentId".into(), Value::from(pid));
    }
    invoke("create_workspace_group", args).await
}

/// `move_workspace_group(id, parentId)` → move a group to a new parent folder
/// (null = top-level). The group's workspaces keep their assignment.
pub async fn move_workspace_group(
    id: i64,
    parent_id: Option<i64>,
) -> Result<WorkspaceGroup, String> {
    if !is_tauri() {
        return browser_post(
            &format!("/browser-api/workspace-groups/{id}/move"),
            serde_json::json!({ "parent_id": parent_id }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("id".into(), Value::from(id));
    if let Some(pid) = parent_id {
        args.insert("parentId".into(), Value::from(pid));
    }
    invoke("move_workspace_group", args).await
}

/// `rename_workspace_group(id, name)` → renamed group (members keep their assignment).
pub async fn rename_workspace_group(id: i64, name: String) -> Result<WorkspaceGroup, String> {
    if !is_tauri() {
        return browser_post(
            &format!("/browser-api/workspace-groups/{id}/rename"),
            serde_json::json!({ "name": name }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("id".into(), Value::from(id));
    args.insert("name".into(), Value::String(name));
    invoke("rename_workspace_group", args).await
}

/// `set_workspace_group_style(id, icon?, color?)` → restyled group. Each argument is
/// tri-state: `None` leaves that field untouched, an empty string clears it, anything
/// else sets it (icon = short text/emoji, color = `#rrggbb`).
pub async fn set_workspace_group_style(
    id: i64,
    icon: Option<String>,
    color: Option<String>,
) -> Result<WorkspaceGroup, String> {
    if !is_tauri() {
        return browser_post(
            &format!("/browser-api/workspace-groups/{id}/style"),
            serde_json::json!({ "icon": icon, "color": color }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("id".into(), Value::from(id));
    if let Some(icon) = icon {
        args.insert("icon".into(), Value::String(icon));
    }
    if let Some(color) = color {
        args.insert("color".into(), Value::String(color));
    }
    invoke("set_workspace_group_style", args).await
}

/// `delete_workspace_group(id)` → group removed; its workspaces become ungrouped.
pub async fn delete_workspace_group(id: i64) -> Result<(), String> {
    if !is_tauri() {
        return browser_delete(&format!("/browser-api/workspace-groups/{id}")).await;
    }
    invoke::<()>("delete_workspace_group", one("id", Value::from(id))).await
}

/// `assign_workspace_to_group(path, groupId)` → move a workspace into a group (null = ungrouped).
pub async fn assign_workspace_to_group(path: String, group_id: Option<i64>) -> Result<(), String> {
    if !is_tauri() {
        return browser_post(
            "/browser-api/workspace-groups/assign",
            serde_json::json!({ "path": path, "group_id": group_id }),
        )
        .await;
    }
    let mut args = Map::new();
    args.insert("path".into(), Value::String(path));
    if let Some(gid) = group_id {
        args.insert("groupId".into(), Value::from(gid));
    }
    invoke::<()>("assign_workspace_to_group", args).await
}

/// `toggle_workspace_favorite(path)` → toggles the star/pin flag of a registered
/// workspace and returns its updated entry (favorites are pinned at the top).
pub async fn toggle_workspace_favorite(path: String) -> Result<WorkspaceEntry, String> {
    if !is_tauri() {
        return browser_post(
            "/browser-api/workspaces/favorite",
            serde_json::json!({ "path": path }),
        )
        .await;
    }
    invoke(
        "toggle_workspace_favorite",
        one("path", Value::String(path)),
    )
    .await
}

/// `create_workspaces_from_dir(dirPath, groupId?)` → one new workspace per immediate
/// subfolder of the directory (existing workspaces are skipped). Desktop only —
/// there is no browser-mode equivalent because it writes into the app data dir.
pub async fn create_workspaces_from_dir(
    dir_path: String,
    group_id: Option<i64>,
) -> Result<Vec<BatchOutcome>, String> {
    let mut args = Map::new();
    args.insert("dirPath".into(), Value::String(dir_path));
    if let Some(gid) = group_id {
        args.insert("groupId".into(), Value::from(gid));
    }
    invoke("create_workspaces_from_dir", args).await
}

/// Writes `taskitty.json` in a user-selected project folder for a registered workspace.
pub async fn write_project_config(
    dir_path: String,
    workspace_path: String,
    replace: bool,
    author_id: Option<i64>,
    author_name: Option<String>,
) -> Result<String, String> {
    let mut args = Map::new();
    args.insert("dirPath".into(), Value::String(dir_path));
    args.insert("workspacePath".into(), Value::String(workspace_path));
    args.insert("replace".into(), Value::Bool(replace));
    if let Some(author_id) = author_id {
        args.insert("authorId".into(), Value::from(author_id));
        if let Some(name) = author_name {
            args.insert("authorName".into(), Value::String(name));
        }
    }

    invoke("write_project_config", args).await
}
