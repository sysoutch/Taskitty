//! Workspace and workspace-group flows: switching, groups, favourites,
//! remembered board selection and workspace export.

use super::*;

/// Reloads the sidebar summaries.
pub async fn refresh_boards(m: AppModel) -> Result<(), String> {
    let boards = crate::ipc::list_boards().await?;
    m.boards.set(boards);
    Ok(())
}

/// Group ids under `root` including `root` itself (card 171). The sidebar's
/// workspace-group filter matches workspaces filed in the picked folder or any
/// of its subfolders, mirroring the nested group trees of the Workspaces view.
pub fn group_subtree_ids(
    groups: &[crate::ipc::WorkspaceGroup],
    root: i64,
) -> std::collections::HashSet<i64> {
    let mut ids = std::collections::HashSet::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if !ids.insert(id) {
            continue;
        } // cycle guard: a group can never be its own ancestor, but stay safe
        for g in groups.iter().filter(|g| g.parent_id == Some(id)) {
            stack.push(g.id);
        }
    }
    ids
}

/// Workspaces visible under the sidebar's workspace-group filter (card 171).
/// `None` means "all groups"; otherwise a workspace matches when its group is
/// `root` or a descendant of it.
pub fn workspaces_for_group_filter(
    list: &[crate::ipc::WorkspaceEntry],
    groups: &[crate::ipc::WorkspaceGroup],
    filter: Option<i64>,
) -> Vec<crate::ipc::WorkspaceEntry> {
    match filter {
        None => list.to_vec(),
        Some(root) => {
            let subtree = group_subtree_ids(groups, root);
            list.iter()
                .filter(|w| w.group_id.map_or(false, |g| subtree.contains(&g)))
                .cloned()
                .collect()
        }
    }
}

/// Effective sidebar group filter (card 171): the stored selection unless its
/// group no longer exists (deleted via the Workspaces view), which falls back
/// to "all groups" instead of hiding every workspace.
pub fn effective_group_filter(
    groups: &[crate::ipc::WorkspaceGroup],
    filter: Option<i64>,
) -> Option<i64> {
    filter.filter(|id| groups.iter().any(|g| g.id == *id))
}

/// The sidebar picker needs a tree, rather than the slash-delimited strings a
/// native select offers. Keep registry order within each level and include
/// malformed/orphaned entries at the end so a bad registry can never make a
/// workspace group impossible to select.
pub fn workspace_group_picker_entries(
    groups: &[crate::ipc::WorkspaceGroup],
) -> Vec<(crate::ipc::WorkspaceGroup, usize)> {
    fn visit(
        groups: &[crate::ipc::WorkspaceGroup],
        parent_id: Option<i64>,
        depth: usize,
        seen: &mut HashSet<i64>,
        out: &mut Vec<(crate::ipc::WorkspaceGroup, usize)>,
    ) {
        let mut siblings: Vec<_> = groups
            .iter()
            .filter(|group| group.parent_id == parent_id)
            .collect();
        siblings.sort_by(|left, right| left.name.to_lowercase().cmp(&right.name.to_lowercase()));
        for group in siblings {
            if !seen.insert(group.id) {
                continue;
            }
            out.push((group.clone(), depth));
            visit(groups, Some(group.id), depth + 1, seen, out);
        }
    }

    let mut out = Vec::with_capacity(groups.len());
    let mut seen = HashSet::with_capacity(groups.len());
    visit(groups, None, 0, &mut seen, &mut out);
    // Registry writes reject cycles, but keep the selector recoverable if an
    // older hand-edited registry contains one or a missing parent id.
    let mut orphans: Vec<_> = groups
        .iter()
        .filter(|group| !seen.contains(&group.id))
        .collect();
    orphans.sort_by(|left, right| left.name.to_lowercase().cmp(&right.name.to_lowercase()));
    for group in orphans {
        if seen.insert(group.id) {
            out.push((group.clone(), 0));
        }
    }
    out
}

/// Pins favorited workspaces at the top of a list (card 189). Stable sort, so the
/// relative order of favorites and of non-favorites is preserved.
pub fn favorites_first(list: Vec<crate::ipc::WorkspaceEntry>) -> Vec<crate::ipc::WorkspaceEntry> {
    let mut out = list;
    out.sort_by_key(|w| !w.favorite); // false (favorites) sorts before true
    out
}

/// Builds the actual workspace switcher's titled sections. Native `<optgroup>`
/// labels work with keyboard navigation and screen readers while avoiding the
/// lossy slash-prefixed flat list. Folder titles are full paths, so identically
/// named child folders remain distinguishable.
pub fn workspace_select_groups(
    list: Vec<crate::ipc::WorkspaceEntry>,
    groups: &[crate::ipc::WorkspaceGroup],
) -> Vec<(String, Vec<crate::ipc::WorkspaceEntry>)> {
    let mut buckets: Vec<(Option<i64>, String, Vec<crate::ipc::WorkspaceEntry>)> = Vec::new();
    for workspace in list {
        let (group_id, label) = match workspace.group_id {
            None => (None, "Ungrouped workspaces".to_string()),
            Some(id) => {
                let path = crate::workspace::group_path(groups, id);
                let label = if path.is_empty() {
                    format!("Unavailable group #{id}")
                } else {
                    path
                };
                (Some(id), label)
            }
        };
        if let Some((_, _, entries)) = buckets.iter_mut().find(|(id, _, _)| *id == group_id) {
            entries.push(workspace);
        } else {
            buckets.push((group_id, label, vec![workspace]));
        }
    }

    // Named folders first, alphabetized by their visible path; ungrouped is a
    // deliberate final catch-all so it does not split related project folders.
    buckets.sort_by(|(left_id, left_label, _), (right_id, right_label, _)| {
        left_id
            .is_none()
            .cmp(&right_id.is_none())
            .then_with(|| left_label.to_lowercase().cmp(&right_label.to_lowercase()))
    });
    for (_, _, entries) in &mut buckets {
        entries.sort_by(|left, right| {
            right
                .favorite
                .cmp(&left.favorite)
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
                .then_with(|| left.path.to_lowercase().cmp(&right.path.to_lowercase()))
        });
    }
    buckets
        .into_iter()
        .map(|(_, label, entries)| (label, entries))
        .collect()
}

/// Reloads the list of known workspaces, their named groups and the active workspace's name.
pub async fn refresh_workspaces(m: AppModel) {
    match crate::ipc::list_workspaces().await {
        Ok(list) => {
            if let Some(active) = list.iter().find(|w| w.active) {
                m.active_workspace_name.set(active.name.clone());
            }
            m.workspaces.set(list);
        }
        Err(e) => set_status(m, format!("failed to load workspaces: {e}")),
    }
    match crate::ipc::list_workspace_groups().await {
        Ok(groups) => m.workspace_groups.set(groups),
        // Groups are optional decoration; the workspace list is the source of truth.
        Err(_) => {}
    }
}

/// Browser-shell preference key. Values are a map because board ids are only
/// unique inside one SQLite workspace, not across the whole Taskitty registry.
pub(super) const LAST_SELECTED_BOARD_STORAGE_KEY: &str = "taskitty.last-selected-board.v1";

/// Returns a persisted board only when it still belongs to the active
/// workspace. Corrupt storage and deleted boards fall back to the caller's
/// normal first-board behavior.
pub(super) fn saved_board_for_workspace(raw: &str, workspace_path: &str, boards: &[Board]) -> Option<i64> {
    serde_json::from_str::<HashMap<String, i64>>(raw)
        .ok()?
        .get(workspace_path)
        .copied()
        .filter(|id| boards.iter().any(|board| board.id == *id))
}

pub(super) fn active_workspace_path(m: AppModel) -> Option<String> {
    m.workspaces
        .get_untracked()
        .into_iter()
        .find(|workspace| workspace.active)
        .map(|workspace| workspace.path)
}

pub(super) fn restored_board_id(m: AppModel, boards: &[Board]) -> Option<i64> {
    let workspace_path = active_workspace_path(m)?;
    let raw = web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| storage.get_item(LAST_SELECTED_BOARD_STORAGE_KEY).ok().flatten())?;
    saved_board_for_workspace(&raw, &workspace_path, boards)
}

pub(super) fn persist_selected_board(m: AppModel, board_id: i64) {
    // A detached comments window selects its task's board only to render that
    // popout; it must not overwrite the main window's navigation preference.
    if detached_comments_context().is_some() {
        return;
    }
    let Some(workspace_path) = active_workspace_path(m) else {
        return;
    };
    let Some(storage) = web_sys::window().and_then(|window| window.local_storage().ok().flatten()) else {
        return;
    };
    let mut saved = storage
        .get_item(LAST_SELECTED_BOARD_STORAGE_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<HashMap<String, i64>>(&raw).ok())
        .unwrap_or_default();
    saved.insert(workspace_path, board_id);
    if let Ok(raw) = serde_json::to_string(&saved) {
        let _ = storage.set_item(LAST_SELECTED_BOARD_STORAGE_KEY, &raw);
    }
}

pub(super) fn select_restored_or_first_board(m: AppModel, boards: &[Board]) {
    if let Some(id) = restored_board_id(m, boards).or_else(|| boards.first().map(|board| board.id)) {
        select_board(m, id);
    } else {
        m.selected.set(0);
    }
}

/// Reloads everything that belongs to the active workspace (boards, milestones,
/// members) and re-selects its first board — used after a workspace switch.
pub async fn reload_workspace_data(m: AppModel) {
    m.editing.set(None); // a card from another database would be stale
    m.board.set(None);
    // Lazy-load state belongs to the previous workspace's boards: drop it and
    // invalidate any in-flight pages of the old database.
    m.list_state.set(HashMap::new());
    m.task_details.set(HashMap::new());
    m.detail_loading.set(Vec::new());
    m.cover_cache.set(Vec::new());
    m.visible_lists.set(Vec::new());
    m.board_scroll_positions.set(HashMap::new());
    // Same for the windowed-render caches (a different database means different rows).
    m.list_scroll_positions.set(HashMap::new());
    m.list_scroll_pinned.set(HashSet::new());
    m.card_heights.set(HashMap::new());
    m.card_est.set(HashMap::new());
    m.card_measure_width.set(HashMap::new());
    m.card_heights_by_pos.set(HashMap::new());
    m.card_windows.set(HashMap::new());
    m.lazy_gen.update(|g| *g = g.wrapping_add(1));
    let boards = match crate::ipc::list_boards().await {
        Ok(boards) => boards,
        Err(e) => {
            set_status(m, format!("failed to load boards after switch: {e}"));
            return;
        }
    };
    // Board ids are scoped to a workspace. Force a real selection transition
    // even when the restored board happens to reuse the previous workspace's
    // numeric id, so filters and lazy loads cannot leak across databases.
    m.selected.set(0);
    m.boards.set(boards.clone());
    select_restored_or_first_board(m, &boards);
    leptos::task::spawn_local(async move {
        if let Ok(v) = crate::ipc::list_milestones().await {
            m.milestones.set(v);
        }
    });
    leptos::task::spawn_local(async move {
        if let Ok(v) = crate::ipc::list_members().await {
            m.members.set(v);
        }
    });
}

/// Reloads the profile identity ("my member") of the active workspace so the
/// rail avatar follows workspace switches; failures stay silent (optional UI).
pub async fn refresh_my_member(m: AppModel) {
    match crate::ipc::get_my_member().await {
        Ok(Some(member)) => m.my_member_name.set(member.name),
        Ok(None) => m.my_member_name.set(String::new()),
        Err(_) => {}
    }
}

/// Switches to the workspace at `path` and reloads all app data from it.
pub async fn switch_to_workspace(m: AppModel, path: String) {
    match crate::ipc::switch_workspace(path).await {
        Ok(entry) => {
            m.active_workspace_name.set(entry.name.clone());
            set_status(m, format!("now in workspace “{}”", entry.name));
            refresh_workspaces(m).await;
            reload_workspace_data(m).await;
            refresh_my_member(m).await;
        }
        Err(e) => set_status(m, format!("cannot open workspace: {e}")),
    }
}

/// Creates a new empty workspace and opens it.
pub async fn create_and_open_workspace(m: AppModel, name: String) {
    match crate::ipc::create_workspace(name).await {
        Ok(entry) => switch_to_workspace(m, entry.path).await,
        Err(e) => set_status(m, format!("cannot create workspace: {e}")),
    }
}

/// Connects a PostgreSQL workspace, or with `copy_from` copies a local one into
/// it first. Either way the new workspace opens once it is ready.
pub async fn connect_postgres_workspace(m: AppModel, url: String, password: String, name: String, copy_from: Option<String>) {
    set_status(m, if copy_from.is_some() { "copying workspace to PostgreSQL…" } else { "connecting to PostgreSQL…" });
    let result = match copy_from {
        Some(source) => crate::ipc::copy_workspace_to_postgres(source, url, password, name).await,
        None => crate::ipc::add_postgres_workspace(url, password, name).await,
    };
    match result {
        Ok(entry) => switch_to_workspace(m, entry.path).await,
        Err(e) => set_status(m, format!("PostgreSQL: {e}")),
    }
}

/// Registers an existing database file (picked in the browser or a scan).
pub async fn add_existing_workspace(m: AppModel, path: String) {
    match crate::ipc::add_workspace(path).await {
        Ok(entry) => {
            refresh_workspaces(m).await;
            set_status(m, format!("added workspace “{}”", entry.name));
        }
        Err(e) => set_status(m, format!("cannot add workspace: {e}")),
    }
}

/// Removes a workspace from the list (the database file is never deleted).
pub async fn forget_workspace_flow(m: AppModel, path: String) {
    match crate::ipc::forget_workspace(path).await {
        Ok(()) => {
            refresh_workspaces(m).await;
            set_status(m, "workspace removed from list");
        }
        Err(e) => set_status(m, format!("cannot remove workspace: {e}")),
    }
}

/// Confirmation + removal in one step (usable as a single-expression click handler).
pub fn request_forget_workspace(m: AppModel, name: String, path: String) {
    let msg = format!(
        "Remove “{}” from the workspace list? The database file itself is not deleted.",
        name
    );
    if !confirm(&msg) {
        return;
    }
    leptos::task::spawn_local(async move { forget_workspace_flow(m, path).await });
}

/// Creates a named group for categorizing workspaces. `parent_id` is the id of
/// the parent folder (`None` = top-level).
pub async fn create_group_flow(m: AppModel, name: String, parent_id: Option<i64>) {
    match crate::ipc::create_workspace_group(name, parent_id).await {
        Ok(group) => {
            refresh_workspaces(m).await;
            set_status(m, format!("created group “{}”", group.name));
        }
        Err(e) => set_status(m, format!("cannot create group: {e}")),
    }
}

/// Moves a group to a new parent folder (`None` = top-level). Its workspaces
/// keep their assignment.
pub async fn move_group_flow(m: AppModel, id: i64, parent_id: Option<i64>) {
    match crate::ipc::move_workspace_group(id, parent_id).await {
        Ok(group) => {
            refresh_workspaces(m).await;
            set_status(m, format!("moved group “{}”", group.name));
        }
        Err(e) => set_status(m, format!("cannot move group: {e}")),
    }
}

/// Renames a group (its workspaces keep their assignment).
pub async fn rename_group_flow(m: AppModel, id: i64, name: String) {
    match crate::ipc::rename_workspace_group(id, name).await {
        Ok(group) => {
            refresh_workspaces(m).await;
            set_status(m, format!("renamed group to “{}”", group.name));
        }
        Err(e) => set_status(m, format!("cannot rename group: {e}")),
    }
}

/// Updates a group's optional display style (icon + color) shown on its head.
/// Each argument is tri-state: `None` leaves that field untouched, an empty
/// string clears it (card 180).
pub async fn set_group_style_flow(
    m: AppModel,
    id: i64,
    icon: Option<String>,
    color: Option<String>,
) {
    match crate::ipc::set_workspace_group_style(id, icon, color).await {
        Ok(group) => {
            refresh_workspaces(m).await;
            set_status(m, format!("updated style for group “{}”", group.name));
        }
        Err(e) => set_status(m, format!("cannot update group style: {e}")),
    }
}

/// Deletes a group; its workspaces become ungrouped but stay registered.
pub async fn delete_group_flow(m: AppModel, id: i64) {
    match crate::ipc::delete_workspace_group(id).await {
        Ok(()) => {
            refresh_workspaces(m).await;
            set_status(m, "group deleted");
        }
        Err(e) => set_status(m, format!("cannot delete group: {e}")),
    }
}

/// Confirmation + deletion in one step (usable as a single-expression click handler).
pub fn request_delete_group(m: AppModel, id: i64, name: String) {
    let msg = format!(
        "Delete the “{name}” group? Its subfolders are removed too. Its workspaces stay registered and simply become ungrouped."
    );
    if !confirm(&msg) {
        return;
    }
    leptos::task::spawn_local(async move { delete_group_flow(m, id).await });
}

/// Moves a workspace into a group (`None` = ungrouped).
pub async fn assign_workspace_to_group_flow(m: AppModel, path: String, group_id: Option<i64>) {
    match crate::ipc::assign_workspace_to_group(path, group_id).await {
        Ok(()) => refresh_workspaces(m).await,
        Err(e) => set_status(m, format!("cannot move workspace to group: {e}")),
    }
}

/// Toggles a workspace's favorite (star/pin) flag; favorites are pinned at the top.
pub async fn toggle_favorite_flow(m: AppModel, path: String) {
    match crate::ipc::toggle_workspace_favorite(path).await {
        Ok(entry) => {
            refresh_workspaces(m).await;
            set_status(
                m,
                if entry.favorite {
                    format!("pinned “{}” as favorite", entry.name)
                } else {
                    format!("unpinned “{}” from favorites", entry.name)
                },
            );
        }
        Err(e) => set_status(m, format!("cannot toggle workspace favorite: {e}")),
    }
}

/// Task 6: exports every board of one registered workspace as Markdown files
/// (desktop only — browser mode has no per-workspace export endpoint and the
/// IPC bridge returns a clear error). Downloads each file sequentially so
/// browsers/desktops don't drop rapid programmatic downloads.
pub async fn export_workspace_markdown_flow(m: AppModel, path: String) {
    match crate::ipc::export_workspace_markdown(&path).await {
        Ok(files) if files.is_empty() => set_status(
            m,
            "no Markdown files to export (workspace has no boards)".to_string(),
        ),
        Ok(files) => {
            crate::board::save_exports(m, crate::board::export_pairs(files), "Markdown").await;
        }
        Err(e) => set_status(m, format!("could not export workspace: {e}")),
    }
}
