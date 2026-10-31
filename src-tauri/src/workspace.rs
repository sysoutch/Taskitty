//! Workspace management. A workspace is one Taskitty SQLite database file
//! `taskitty.sqlite` by default, but any `.sqlite` / `.taskitty` file that
//! carries the 19-table Unity schema (`board`, `list`, `card`, ...) plus a few
//! Rust-side additions (e.g. `board_member`) that are created on open.
//!
//! The registry of known workspaces and the active selection persists in
//! `<data dir>/workspaces.json`. On startup the app seeds it with every
//! workspace file found (top level only) in the data directory and in the
//! current working directory, so template databases such as
//! `Documentation.sqlite` next to a dev checkout are offered
//! for switching without any manual step.

use std::path::{Path, PathBuf};

/// A named group that categorizes registered workspaces in the Workspaces view.
/// Groups are nestable: a group with `parent_id = None` is a top-level folder,
/// and a group with `parent_id = Some(id)` is a subfolder of that group.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceGroup {
    pub id: i64,
    pub name: String,
    /// Stable reference alias (`#tk:workspacegroup:<alias>`). Derived from the
    /// display name when the group is created and then persisted — renaming the
    /// group never changes its alias.
    #[serde(default)]
    pub alias: String,
    /// The id of the parent group (folder). `None` = top-level folder.
    /// Old registries without this field deserialize as `None` (top-level).
    #[serde(default)]
    pub parent_id: Option<i64>,
    /// Optional short display icon (emoji or symbol) for the group head in the
    /// sidebar; `None` renders the default folder mark. Free-form text so any
    /// emoji works — validated to a small length cap on write. Old registries
    /// without this field deserialize as `None`.
    #[serde(default)]
    pub icon: Option<String>,
    /// Optional `#rrggbb` color for the group head mark; `None` uses the theme
    /// accent. Stored lowercase, validated on write. Old registries without
    /// this field deserialize as `None`.
    #[serde(default)]
    pub color: Option<String>,
}

/// One row of the workspace list shown to the user (IPC payload).
#[derive(Clone, Debug, serde::Serialize)]
pub struct WorkspaceEntry {
    /// Display label: the file name without extension.
    pub name: String,
    /// Absolute path of the database file.
    pub path: String,
    /// Stable reference alias (`#tk:workspace:<alias>`). Derived from the display
    /// name at first registration and persisted in the registry — it never changes
    /// when the workspace is renamed.
    pub alias: String,
    /// True for the workspace currently open in this app instance.
    pub active: bool,
    /// True for the built-in default (`taskitty.sqlite`), which cannot be removed.
    pub default: bool,
    /// Group id when the workspace is assigned to a named group (None = ungrouped).
    pub group_id: Option<i64>,
    /// True when the workspace is pinned as a favorite (star; shown first in lists).
    pub favorite: bool,
    /// True when this registered database is Taskitty's local cache for an
    /// online workspace. It must not be offered as a source for creating a
    /// second online workspace.
    pub online_cache: bool,
    /// Local checkout associated with this workspace, when configured.
    pub project_dir: Option<String>,
}

/// One entry of a folder listing (workspace browser).
#[derive(Clone, Debug, serde::Serialize)]
pub struct DirEntry {
    pub name: String,
    /// Absolute path of the entry (use as `dirPath` to navigate into it).
    pub path: String,
    pub is_dir: bool,
}

/// Result of [`list_dir`]: the resolved folder, its parent (`None` at a file
/// system root) and the sorted entries.
#[derive(Clone, Debug, serde::Serialize)]
pub struct DirListing {
    pub current: String,
    pub parent: Option<String>,
    pub entries: Vec<DirEntry>,
}

/// The persisted workspace registry (`workspaces.json`). Tolerates missing or
/// corrupt files by falling back to an empty registry.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Registry {
    /// Absolute paths of known workspace databases; the default is always first.
    pub workspaces: Vec<String>,
    /// The workspace that was open in the previous session (if any).
    #[serde(default)]
    pub active: Option<String>,
    /// Per-workspace "my member" selection (workspace path → member id) used by
    /// the desktop profile and comment attribution. Member ids are per-database,
    /// so the choice is stored next to each workspace it applies to.
    #[serde(default)]
    pub members: std::collections::HashMap<String, i64>, // profile selection
    /// Named groups for categorizing workspaces (registry order = display order).
    #[serde(default)]
    pub groups: Vec<WorkspaceGroup>,
    /// Workspace path → group id. Workspaces without an entry are ungrouped.
    #[serde(default)]
    pub group_of: std::collections::HashMap<String, i64>,
    /// Stable reference alias per workspace (registry path spelling → slug), used by
    /// `#tk:workspace:<alias>` refs. Backfilled from the display name at first sight;
    /// persisted afterwards so renaming a workspace never changes its alias.
    #[serde(default)]
    pub aliases: std::collections::HashMap<String, String>,
    /// Paths of workspaces pinned as favorites (registry spelling). Favorites are
    /// shown first in the workspace lists and carry a star mark.
    #[serde(default)]
    pub favorites: std::collections::HashSet<String>,
    /// Optional user-facing labels for registered databases. Online caches use
    /// this to retain the shared workspace's name instead of exposing its UUID
    /// file name; ordinary local databases continue to use their file stem.
    #[serde(default)]
    pub display_names: std::collections::HashMap<String, String>,
    /// Local files deliberately replaced by an online cache. They stay on disk
    /// as recoverable backups but must not be re-added by startup scanning.
    #[serde(default)]
    pub suppressed: std::collections::HashSet<String>,
    /// Remote workspace id -> original local source path for conversions made
    /// on this device. Keeping this association lets a remote-only deletion
    /// restore the original local workspace instead of merely exposing the
    /// downloaded cache as the recovery copy.
    #[serde(default)]
    pub online_sources: std::collections::HashMap<String, String>,
    /// Registered workspace path -> local project checkout containing taskitty.json.
    /// This is the reverse lookup used by task automation to locate its working tree.
    #[serde(default)]
    pub project_dirs: std::collections::HashMap<String, String>,
}

impl Registry {
    pub fn load(file: &Path) -> Self {
        let mut reg: Registry = std::fs::read_to_string(file)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        // Old files predate aliases: derive them now so every entry is addressable.
        reg.backfill_aliases();
        reg
    }

    /// Persists the registry (creates parent folders as needed). Backfills any
    /// missing stable aliases first, so a save always stores a complete registry.
    pub fn save(&mut self, file: &Path) -> Result<(), String> {
        self.backfill_aliases();
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(file, json).map_err(|e| format!("cannot save workspace list: {e}"))
    }

    /// The member id the user marked as their own in this workspace (if any),
    /// matched case-insensitively on Windows/macOS like every other path here.
    pub fn my_member_for(&self, workspace_path: &str) -> Option<i64> {
        self.members.iter().find(|(path, _)| same_path_str(path, workspace_path)).map(|(_, id)| *id)
    }

    /// Remembers (or clears with `None`) the "my member" choice for a workspace.
    pub fn set_my_member(&mut self, workspace_path: &str, member_id: Option<i64>) {
        match member_id {
            Some(id) => { self.members.insert(workspace_path.to_string(), id); }
            None => { self.members.retain(|path, _| !same_path_str(path, workspace_path)); }
        }
    }

    /// Fills in every missing stable alias so each group and workspace is addressable by
    /// `#tk:` ref. Aliases derive from the CURRENT display name only at first sight; once
    /// stored they are kept forever (renames never touch them). Collisions get a `-2`,
    /// `-3`… suffix in registry order, which makes the result deterministic for a given file.
    pub fn backfill_aliases(&mut self) {
        // Groups: alias lives on the group itself (its own namespace — refs use a different kind).
        let mut taken: std::collections::HashSet<String> =
            self.groups.iter().map(|g| g.alias.to_lowercase()).collect();
        for group in &mut self.groups {
            if !group.alias.trim().is_empty() {
                continue;
            }
            let base = alias_from_name(&group.name).unwrap_or_else(|| format!("group-{}", group.id));
            group.alias = unique_alias(base, &taken);
            taken.insert(group.alias.to_lowercase());
        }

        // Workspaces: path → alias map (registry spelling of the path as key).
        let mut taken: std::collections::HashSet<String> =
            self.aliases.values().map(|a| a.to_lowercase()).collect();
        for path in self.workspaces.iter() {
            if self.aliases.iter().any(|(key, _)| same_path_str(key, path)) {
                continue;
            }
            let base = alias_from_name(&display_name(Path::new(path))).unwrap_or_else(|| "workspace".to_string());
            let alias = unique_alias(base, &taken);
            taken.insert(alias.to_lowercase());
            self.aliases.insert(path.clone(), alias);
        }
    }
}

/// Derives a stable reference alias from a display name: lowercase ASCII slug where every
/// run of non-alphanumeric characters collapses to a single `-` (so spaces, punctuation and
/// unicode all become token-safe). Returns `None` when nothing usable remains — callers pick
/// a fallback. The result is what makes `#tk:` refs work for names that contain whitespace.
pub fn alias_from_name(name: &str) -> Option<String> {
    let mut slug = String::new();
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() { None } else { Some(slug) }
}

/// Picks an unused variant of `base` against the taken set (case-insensitive): on a
/// collision appends `-2`, `-3`, … until the alias is free.
fn unique_alias(base: String, taken: &std::collections::HashSet<String>) -> String {
    if !taken.contains(&base.to_lowercase()) {
        return base;
    }
    let mut n = 2u32;
    loop {
        let candidate = format!("{base}-{n}");
        if !taken.contains(&candidate.to_lowercase()) {
            return candidate;
        }
        n += 1;
    }
}

/// The stable alias registered for `path` (case-insensitive on Windows/macOS, like every
/// other path comparison here). `None` when the workspace is not registered.
pub fn alias_for(reg: &Registry, path: &str) -> Option<String> {
    reg.aliases.iter().find(|(key, _)| same_path_str(key, path)).map(|(_, alias)| alias.clone())
}

/// Removes a workspace's alias entry (used when the workspace is forgotten).
pub fn forget_alias(reg: &mut Registry, path: &str) {
    reg.aliases.retain(|key, _| !same_path_str(key, path));
}

/// Sets the user-facing label for a registered workspace. The path remains the
/// stable identity for switching and service requests; only presentation changes.
pub fn set_display_name(reg: &mut Registry, path: &str, name: &str) -> Result<(), String> {
    let key = canonical_path(reg, path).ok_or_else(|| "workspace is not registered".to_string())?;
    let name = name.trim();
    if name.is_empty() { return Err("workspace display name cannot be empty".into()); }
    reg.display_names.insert(key, name.to_string());
    Ok(())
}

/// Removes a database from the visible registry without touching its file.
/// Callers that expose this as a user action still enforce default-workspace
/// protections; conversion uses it to replace a local entry with its online cache.
pub fn unregister_workspace(reg: &mut Registry, path: &str) {
    reg.workspaces.retain(|known| !same_path_str(known, path));
    reg.favorites.retain(|known| !same_path_str(known, path));
    reg.group_of.retain(|known, _| !same_path_str(known, path));
    reg.members.retain(|known, _| !same_path_str(known, path));
    reg.display_names.retain(|known, _| !same_path_str(known, path));
    reg.project_dirs.retain(|known, _| !same_path_str(known, path));
    forget_alias(reg, path);
}

/// Hides a converted local source until it is deliberately registered again.
pub fn suppress_workspace(reg: &mut Registry, path: &str) {
    unregister_workspace(reg, path);
    reg.suppressed.insert(path.trim().to_string());
}

/// Marks an explicitly added or opened database visible again.
pub fn unsuppress_workspace(reg: &mut Registry, path: &str) {
    reg.suppressed.retain(|known| !same_path_str(known, path));
}

/// Records the source that was converted into an online workspace. The map is
/// intentionally local-only metadata: it is never sent to the shared service
/// and does not affect the source SQLite file.
pub fn remember_online_source(reg: &mut Registry, workspace_id: &str, source: &str) {
    if !workspace_id.trim().is_empty() && !source.trim().is_empty() {
        reg.online_sources
            .insert(workspace_id.trim().to_string(), source.trim().to_string());
    }
}

/// Removes and returns the original local source recorded for a remote
/// workspace. A missing value is normal for workspaces created by older
/// Taskitty versions or opened from another device.
pub fn take_online_source(reg: &mut Registry, workspace_id: &str) -> Option<String> {
    reg.online_sources.remove(workspace_id.trim())
}

/// Replaces a legacy managed-cache registration with a real local workspace.
/// The caller is responsible for creating `destination` from a consistent
/// SQLite backup first. Keeping this registry move separate means a failed
/// filesystem write can never leave the cache hidden without a local source.
pub fn promote_online_cache_to_local(
    reg: &mut Registry,
    cache_path: &str,
    destination: &str,
    display_name: &str,
) -> Result<(), String> {
    if !reg.workspaces.iter().any(|known| same_path_str(known, cache_path)) {
        return Err("the managed cache is not registered".into());
    }
    if reg.workspaces.iter().any(|known| same_path_str(known, destination)) {
        return Err("the local workspace destination is already registered".into());
    }

    let favorite = is_favorite(reg, cache_path);
    let group = group_id_for(reg, cache_path);
    let project = reg.project_dirs.iter()
        .find(|(known, _)| same_path_str(known, cache_path))
        .map(|(_, project)| project.clone());

    // The cache is retained on disk as an emergency recovery copy, but should
    // no longer appear as a second workspace or be rediscovered at startup.
    suppress_workspace(reg, cache_path);
    reg.workspaces.push(destination.to_string());
    unsuppress_workspace(reg, destination);
    set_display_name(reg, destination, display_name)?;
    if favorite { set_favorite(reg, destination, true)?; }
    if let Some(group) = group { assign_workspace(reg, destination, Some(group))?; }
    if let Some(project) = project { reg.project_dirs.insert(destination.to_string(), project); }
    Ok(())
}

/// True for file names that can be a Taskitty workspace database.
pub fn is_workspace_file(file_name: &str) -> bool {
    let lower = file_name.to_lowercase();
    lower.ends_with(".sqlite") || lower.ends_with(".taskitty")
}

/// Per-user data directory (`%APPDATA%\taskitty` on Windows), matching the
/// default database location used since before workspaces existed.
///
/// `TASKITTY_DATA_DIR` overrides the base for portable installs and test
/// isolation: when set to a non-empty path, every derived file (registry,
/// token, companion stores) lives under that directory instead.
pub fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("TASKITTY_DATA_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    dirs::data_dir()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default()
        .join("taskitty")
}

/// The built-in default workspace database (always available, never removable).
pub fn default_db_path() -> PathBuf {
    data_dir().join("taskitty.sqlite")
}

/// Where the registry is stored.
pub fn registry_file() -> PathBuf {
    data_dir().join("workspaces.json")
}

/// Local bearer token for the optional localhost automation API. It is kept
/// beside the workspace registry rather than inside a Unity-compatible DB.
pub fn api_token_file() -> PathBuf {
    data_dir().join("api-token")
}

/// Case handling for path comparison: Windows (and macOS) file systems are
/// case-insensitive, Linux is not.
pub fn same_path_str(a: &str, b: &str) -> bool {
    if cfg!(target_os = "windows") || cfg!(target_os = "macos") {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Human label for a workspace file: the file name without extension.
pub fn display_name(path: &Path) -> String {
    if crate::sql::is_postgres_url(&path.to_string_lossy()) {
        return crate::pg_workspace::database_name(&path.to_string_lossy());
    }
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "workspace".to_string())
}

/// Turns user input into a safe file name for `create_workspace`: keeps ASCII
/// letters, digits and `-`/`_`/`.`, maps whitespace or unsafe characters to `_`,
/// strips leading/trailing dots and underscores. Falls back to `"workspace"`
/// when nothing usable remains.
pub fn sanitize_workspace_name(input: &str) -> String {
    let cleaned: String = input
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '.' || c == '_');
    if trimmed.is_empty() { "workspace".to_string() } else { trimmed.to_string() }
}

/// First free `<stem>_copy[_n].sqlite` path in `dir` for a workspace copy (card 312).
pub fn copy_destination(dir: &Path, source: &Path) -> PathBuf {
    let stem = sanitize_workspace_name(&display_name(source));
    let mut candidate = dir.join(format!("{stem}_copy.sqlite"));
    let mut n = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{stem}_copy_{n}.sqlite"));
        n += 1;
    }
    candidate
}

/// Writes a consistent snapshot of the database behind `conn` to `dest` with
/// `VACUUM INTO` (works on the live, open workspace without closing it).
pub fn snapshot_database(conn: &crate::sql::Connection, dest: &Path) -> Result<(), String> {
    conn.execute("VACUUM INTO ?1", [dest.to_string_lossy().as_ref()])
        .map(|_| ())
        .map_err(|e| format!("cannot copy workspace to {}: {e}", dest.display()))
}

/// Prepares one row for `list_workspaces`: display name, stable alias and group
/// assignment all come from the registry.
pub fn entry_for(reg: &Registry, path: &str, active_path: &Path) -> WorkspaceEntry {
    let default = same_path_str(path, &default_db_path().to_string_lossy());
    WorkspaceEntry {
        name: reg.display_names.iter().find(|(known, _)| same_path_str(known, path)).map(|(_, name)| name.clone()).unwrap_or_else(|| display_name(Path::new(path))),
        path: path.to_string(),
        alias: alias_for(reg, path).unwrap_or_else(|| "workspace".into()),
        active: same_path_str(path, &active_path.to_string_lossy()),
        default,
        group_id: group_id_for(reg, path),
        favorite: is_favorite(reg, path),
        online_cache: is_online_cache_path(Path::new(path)),
        project_dir: reg.project_dirs.iter().find(|(known, _)| same_path_str(known, path)).map(|(_, dir)| dir.clone()),
    }
}

/// Whether `path` belongs to Taskitty's managed online-workspace cache folder.
/// The caller still validates database files normally; this only establishes
/// their workspace mode for UI and upload safety.
pub fn is_online_cache_path(path: &Path) -> bool {
    let cache_dir = data_dir().join("online-workspaces");
    path.parent().is_some_and(|parent| same_path_str(&parent.to_string_lossy(), &cache_dir.to_string_lossy()))
        && path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("sqlite"))
}

/// The id a new group should get (max existing id + 1, starting at 1).
pub fn next_group_id(reg: &Registry) -> i64 {
    reg.groups.iter().map(|g| g.id).max().unwrap_or(0) + 1
}

/// Creates a named group. Names are trimmed; empty names and duplicates
/// (case-insensitive, like the path comparisons above) are rejected. The
/// duplicate check is per-parent (siblings must be unique), so the same folder
/// name may appear under different parents. The stable alias is derived from
/// the name at creation only — it is persisted with the group and never changes
/// when the group is renamed.
pub fn create_group(reg: &mut Registry, name: &str, parent_id: Option<i64>) -> Result<WorkspaceGroup, String> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err("group name cannot be empty".into());
    }
    if let Some(pid) = parent_id {
        if !reg.groups.iter().any(|g| g.id == pid) {
            return Err(format!("no workspace group with id {pid}"));
        }
    }
    if reg.groups.iter().any(|g| g.parent_id == parent_id && g.name.eq_ignore_ascii_case(clean)) {
        return Err(format!("a group named “{clean}” already exists in this folder"));
    }
    let id = next_group_id(reg);
    let taken: std::collections::HashSet<String> = reg.groups.iter().map(|g| g.alias.to_lowercase()).collect();
    let base = alias_from_name(clean).unwrap_or_else(|| format!("group-{id}"));
    let group = WorkspaceGroup { id, name: clean.to_string(), alias: unique_alias(base, &taken), parent_id, icon: None, color: None };
    reg.groups.push(group.clone());
    Ok(group)
}

/// Renames a group; its workspaces keep their assignment and — importantly for
/// `#tk:workspacegroup:<alias>` refs — so does its stable alias. The duplicate
/// check is per-parent (siblings must be unique).
pub fn rename_group(reg: &mut Registry, id: i64, name: &str) -> Result<WorkspaceGroup, String> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err("group name cannot be empty".into());
    }
    let parent_id = reg
        .groups
        .iter()
        .find(|g| g.id == id)
        .map(|g| g.parent_id)
        .ok_or_else(|| format!("no workspace group with id {id}"))?;
    if reg.groups.iter().any(|g| g.id != id && g.parent_id == parent_id && g.name.eq_ignore_ascii_case(clean)) {
        return Err(format!("a group named “{clean}” already exists in this folder"));
    }
    let group = reg
        .groups
        .iter_mut()
        .find(|g| g.id == id)
        .ok_or_else(|| format!("no workspace group with id {id}"))?;
    group.name = clean.to_string();
    Ok(group.clone())
}

/// Updates a group's optional display style — the short `icon` (emoji/symbol)
/// and hex `color` shown on its sidebar head. Each argument is tri-state:
/// `None` leaves that field untouched, an empty string clears it, anything
/// else sets it. Icons are free-form text capped at 16 characters so any emoji
/// or symbol works; colors must be `#rrggbb` and are stored lowercase.
pub fn set_group_style(reg: &mut Registry, id: i64, icon: Option<&str>, color: Option<&str>) -> Result<WorkspaceGroup, String> {
    let group = reg.groups.iter_mut().find(|g| g.id == id).ok_or_else(|| format!("no workspace group with id {id}"))?;
    if let Some(raw) = icon {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            group.icon = None;
        } else {
            if trimmed.chars().count() > 16 { return Err("group icon must be at most 16 characters".into()); }
            group.icon = Some(trimmed.to_string());
        }
    }
    if let Some(raw) = color {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            group.color = None;
        } else {
            let hex = trimmed.strip_prefix('#').ok_or_else(|| "group color must look like #rrggbb".to_string())?;
            if hex.len() != 6 || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f' | b'A'..=b'F')) {
                return Err("group color must look like #rrggbb".into());
            }
            group.color = Some(format!("#{hex}").to_lowercase());
        }
    }
    Ok(group.clone())
}

/// Deletes a group and all of its subfolders (cascade). The workspaces assigned
/// to any of them become ungrouped but stay registered.
pub fn delete_group(reg: &mut Registry, id: i64) -> Result<(), String> {
    if !reg.groups.iter().any(|g| g.id == id) {
        return Err(format!("no workspace group with id {id}"));
    }
    // Collect the group and every descendant (subfolder, sub-subfolder, …).
    let mut to_delete: std::collections::HashSet<i64> = vec![id].into_iter().collect();
    let mut stack = vec![id];
    while let Some(current) = stack.pop() {
        for g in reg.groups.iter() {
            if g.parent_id == Some(current) && !to_delete.contains(&g.id) {
                to_delete.insert(g.id);
                stack.push(g.id);
            }
        }
    }
    reg.groups.retain(|g| !to_delete.contains(&g.id));
    reg.group_of.retain(|_, gid| !to_delete.contains(gid));
    Ok(())
}

/// Is `ancestor_id` an ancestor of `descendant_id` (walking up the `parent_id`
/// chain)? Returns true for the group itself as well, so it doubles as a
/// "self or descendant" check.
pub fn is_ancestor_of(reg: &Registry, ancestor_id: i64, descendant_id: i64) -> bool {
    let mut current = descendant_id;
    loop {
        match reg.groups.iter().find(|g| g.id == current) {
            None => return false,
            Some(g) => {
                if g.id == ancestor_id {
                    return true;
                }
                match g.parent_id {
                    None => return false,
                    Some(parent) => current = parent,
                }
            }
        }
    }
}

/// Moves a group to a new parent folder (`None` = top-level). The group's
/// workspaces keep their assignment. Rejects moving a group under itself or
/// one of its own subfolders (which would create a cycle).
pub fn move_group(reg: &mut Registry, id: i64, parent_id: Option<i64>) -> Result<WorkspaceGroup, String> {
    if let Some(pid) = parent_id {
        if !reg.groups.iter().any(|g| g.id == pid) {
            return Err(format!("no workspace group with id {pid}"));
        }
        if is_ancestor_of(reg, id, pid) {
            return Err("cannot move a folder under itself or one of its subfolders".into());
        }
    }
    let group = reg
        .groups
        .iter_mut()
        .find(|g| g.id == id)
        .ok_or_else(|| format!("no workspace group with id {id}"))?;
    group.parent_id = parent_id;
    Ok(group.clone())
}

/// Assigns a registered workspace to a group (`None` = ungrouped). The mapping
/// is stored under the registry's own spelling of the path.
pub fn assign_workspace(reg: &mut Registry, path: &str, group_id: Option<i64>) -> Result<(), String> {
    let key = reg
        .workspaces
        .iter()
        .find(|x| same_path_str(x, path.trim()))
        .ok_or_else(|| "workspace is not registered".to_string())?;
    match group_id {
        Some(gid) => {
            if !reg.groups.iter().any(|g| g.id == gid) {
                return Err(format!("no workspace group with id {gid}"));
            }
            reg.group_of.insert(key.clone(), gid);
        }
        None => {
            reg.group_of.retain(|k, _| !same_path_str(k, path.trim()));
        }
    }
    Ok(())
}

/// True when the registered workspace at `path` is pinned as a favorite. The match
/// is case-insensitive on Windows/macOS like every other path comparison here.
pub fn is_favorite(reg: &Registry, path: &str) -> bool {
    reg.favorites.iter().any(|f| same_path_str(f, path.trim()))
}

/// Pins (`favorite = true`) or unpins (`false`) a registered workspace. The flag is
/// stored under the registry's own spelling of the path; unknown paths error.
pub fn set_favorite(reg: &mut Registry, path: &str, favorite: bool) -> Result<(), String> {
    let key = reg
        .workspaces
        .iter()
        .find(|x| same_path_str(x, path.trim()))
        .ok_or_else(|| "workspace is not registered".to_string())?;
    if favorite {
        reg.favorites.insert(key.clone());
    } else {
        reg.favorites.retain(|f| !same_path_str(f, key));
    }
    Ok(())
}

/// Toggles the favorite flag of a registered workspace and returns the new state.
pub fn toggle_favorite(reg: &mut Registry, path: &str) -> Result<bool, String> {
    let next = !is_favorite(reg, path);
    set_favorite(reg, path, next)?;
    Ok(next)
}

/// The registry spelling of a registered workspace (case-insensitive match).
pub fn canonical_path(reg: &Registry, path: &str) -> Option<String> {
    reg.workspaces.iter().find(|x| same_path_str(x, path.trim())).cloned()
}

/// Group id for a workspace path (None = ungrouped or not registered).
pub fn group_id_for(reg: &Registry, path: &str) -> Option<i64> {
    reg.workspaces
        .iter()
        .find(|x| same_path_str(x, path))
        .and_then(|key| reg.group_of.get(key).copied())
}

/// Ensures the registry starts with the default database and adds any
/// workspace files found **top level** in `scan_dirs` (skipping hidden
/// entries). Returns true when anything changed.
pub fn seed(reg: &mut Registry, scan_dirs: &[PathBuf]) -> bool {
    let before = reg.workspaces.clone();
    let default = default_db_path().to_string_lossy().into_owned();

    // Default first; keep the previously known workspaces in order.
    let mut next: Vec<String> = if reg.suppressed.iter().any(|path| same_path_str(path, &default)) { Vec::new() } else { vec![default.clone()] };
    for p in &reg.workspaces {
        if !reg.suppressed.iter().any(|path| same_path_str(path, p)) && !same_path_str(p, &default) && !next.iter().any(|x| same_path_str(x, p)) {
            next.push(p.clone());
        }
    }
    // Adopt template/legacy databases that sit directly in the scanned folders.
    for dir in scan_dirs {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') || !is_workspace_file(&name) {
                    continue;
                }
                let path_str = entry.path().to_string_lossy().into_owned();
                if Path::new(&path_str).is_file() && !reg.suppressed.iter().any(|path| same_path_str(path, &path_str)) && !next.iter().any(|x| same_path_str(x, &path_str)) {
                    next.push(path_str);
                }
            }
        }
    }

    reg.workspaces = next;
    reg.workspaces != before
}

/// Lists a folder for the workspace browser. An empty `path` means the current
/// working directory (dev runs start in the project root, where the template
/// workspaces live). Hidden entries are skipped; directories come first.
pub fn list_dir(path: &str) -> Result<DirListing, String> {
    let base = if path.trim().is_empty() {
        std::env::current_dir().map_err(|e| format!("cannot resolve the current directory: {e}"))?
    } else {
        PathBuf::from(path)
    };
    if !base.is_dir() {
        return Err(format!("no such folder: {}", base.display()));
    }

    let mut entries = Vec::new();
    for entry in std::fs::read_dir(&base).map_err(|e| format!("cannot list {}: {e}", base.display()))? {
        let Ok(entry) = entry else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        entries.push(DirEntry {
            name,
            path: entry.path().to_string_lossy().into_owned(),
            is_dir,
        });
    }
    // Folders first, then files; each group case-insensitively alphabetical.
    entries.sort_by(|a, b| match (a.is_dir, b.is_dir) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
    });

    let parent = base
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_string_lossy().into_owned());
    Ok(DirListing { current: base.to_string_lossy().into_owned(), parent, entries })
}

/// Per-item outcome of [`create_workspaces_from_dir`] (`"created"`, `"skipped"` or `"failed"`).
#[derive(Clone, Debug, serde::Serialize)]
pub struct BatchOutcome {
    /// Subfolder name the workspace was derived from.
    pub name: String,
    /// `"created"`, `"skipped"` (name/path already registered) or `"failed"`.
    pub status: &'static str,
    /// Failure reason for `"failed"` items; empty otherwise.
    #[serde(default)]
    pub detail: Option<String>,
}

/// Creates one workspace per immediate subdirectory of `dir` and registers each into the
/// optional group (`group_id` wins over `group_alias`, which accepts `web-tools` or
/// `#tk:workspacegroup:web-tools`). Hidden folders are skipped. A subfolder whose sanitized
/// name or target path already matches a registered workspace case-insensitively is skipped,
/// so rerunning on the same folder never duplicates; an unregistered `.sqlite` file with the
/// right name in the data directory is adopted only when it passes [`validate_taskitty_db`].
pub fn create_workspaces_from_dir(dir: &Path, group_id: Option<i64>, group_alias: Option<&str>) -> Result<Vec<BatchOutcome>, String> {
    create_workspaces_from_dir_in(dir, &data_dir(), &registry_file(), group_id, group_alias)
}

/// Core of [`create_workspaces_from_dir`] with the data directory and registry file made
/// explicit so tests can run against temporary folders.
pub fn create_workspaces_from_dir_in(
    dir: &Path,
    target_dir: &Path,
    reg_file: &Path,
    group_id: Option<i64>,
    group_alias: Option<&str>,
) -> Result<Vec<BatchOutcome>, String> {
    if !dir.is_dir() {
        return Err(format!("no such folder: {}", dir.display()));
    }

    let mut subdirs = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))? {
        let Ok(entry) = entry else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        subdirs.push(name);
    }
    subdirs.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));

    let mut reg = Registry::load(reg_file);

    // Resolve the target group up front so a bad id/alias aborts before anything is created.
    let gid = match (group_id, group_alias) {
        (Some(_), Some(_)) => return Err("pass either a group id or an alias, not both".into()),
        (Some(id), None) => {
            if !reg.groups.iter().any(|g| g.id == id) {
                return Err(format!("no workspace group with id {id}"));
            }
            Some(id)
        }
        (None, Some(raw)) => {
            let alias = raw.trim().strip_prefix("#tk:workspacegroup:").unwrap_or(raw.trim());
            if alias.is_empty() {
                return Err("group alias is empty".into());
            }
            match reg.groups.iter().find(|g| g.alias.eq_ignore_ascii_case(alias)) {
                Some(g) => Some(g.id),
                None => return Err(format!("no workspace group with alias '{alias}'")),
            }
        }
        (None, None) => None,
    };

    // Case-insensitive duplicate check against registered paths and their file stems.
    // Owned copy: the loop below pushes into `reg.workspaces`, so we cannot keep a borrow on it.
    let known_paths: Vec<String> = reg.workspaces.clone();
    let mut known_stems: std::collections::HashSet<String> = reg
        .workspaces
        .iter()
        .filter_map(|p| Path::new(p).file_stem())
        .map(|s| s.to_string_lossy().to_lowercase())
        .collect();

    let mut outcomes = Vec::with_capacity(subdirs.len());
    for name in subdirs {
        let safe_name = sanitize_workspace_name(&name);
        if safe_name.is_empty() {
            outcomes.push(BatchOutcome { name, status: "failed", detail: Some("no usable characters in the folder name".into()) });
            continue;
        }
        let target = target_dir.join(format!("{safe_name}.sqlite"));
        let path_str = target.to_string_lossy().into_owned();
        if known_paths.iter().any(|x| same_path_str(x, &path_str)) || known_stems.contains(&safe_name.to_lowercase()) {
            outcomes.push(BatchOutcome { name, status: "skipped", detail: None });
            continue;
        }
        // `AppDb::open` applies the Unity DDL, so a fresh file becomes a valid workspace.
        let result = if target.exists() {
            // File already there but unregistered: only adopt it when it really is a Taskitty database.
            validate_taskitty_db(&target)
        } else {
            crate::db::AppDb::open(&target).map(|_| ()).map_err(|e| format!("cannot create {}: {e}", target.display()))
        };
        match result {
            Ok(()) => {
                reg.workspaces.push(path_str.clone());
                if let Some(gid) = gid {
                    reg.group_of.insert(path_str, gid);
                }
                // Two different folders may sanitize to the same name; keep the batch deterministic.
                known_stems.insert(safe_name.to_lowercase());
                outcomes.push(BatchOutcome { name, status: "created", detail: None });
            }
            Err(e) => outcomes.push(BatchOutcome { name, status: "failed", detail: Some(e) }),
        }
    }

    reg.save(reg_file)?; // backfills the new workspaces' stable aliases before writing
    Ok(outcomes)
}

/// Depth / result caps so scanning a huge tree (e.g. `C:/`) stays responsive.
const SCAN_MAX_DEPTH: usize = 16;
const SCAN_MAX_FILES: usize = 4096;

/// Recursively collects workspace database files under `dir` (skipping hidden
/// entries and unreadable folders). Results are sorted by depth, then name.
pub fn scan_dir_for_dbs(dir: &Path) -> Result<Vec<PathBuf>, String> {
    if !dir.is_dir() {
        return Err(format!("no such folder: {}", dir.display()));
    }
    let mut found = Vec::new();
    walk_for_dbs(dir, 0, &mut found)?;
    // Depth first (component count), then file name.
    found.sort_by(|a, b| {
        a.components()
            .count()
            .cmp(&b.components().count())
            .then_with(|| {
                let file_name = |p: &Path| p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                file_name(a).to_lowercase().cmp(&file_name(b).to_lowercase())
            })
    });
    Ok(found)
}

fn walk_for_dbs(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) -> Result<(), String> {
    if depth > SCAN_MAX_DEPTH || found.len() >= SCAN_MAX_FILES {
        return Ok(());
    }
    // Unreadable folders (permissions) are skipped instead of aborting the scan.
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok(()) };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        // `file_type` does not follow symlinks, so linked folders are not descended into.
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            walk_for_dbs(&path, depth + 1, found)?;
        } else if is_workspace_file(&name) && path.is_file() {
            found.push(path);
        }
    }
    Ok(())
}

/// Checks that `path` exists and looks like a Taskitty workspace database: it
/// must carry at least one of the core tables (`board`, `list`, `card`). This
/// keeps arbitrary SQLite files from being adopted (or opened) by accident -
/// opening runs the Unity DDL, which would otherwise stamp 19 empty tables
/// into a foreign file.
pub fn validate_taskitty_db(path: &Path) -> Result<(), String> {
    if crate::sql::is_postgres_url(&path.to_string_lossy()) {
        return crate::db::AppDb::open(path).map(|_| ()).map_err(|e| format!("cannot open {}: {e}", path.display()));
    }
    if !path.is_file() {
        return Err(format!("no such file: {}", path.display()));
    }
    let conn = rusqlite::Connection::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let core_tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('board','list','card')",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if core_tables == 0 {
        return Err(format!(
            "{} is not a Taskitty workspace database (no board/list/card tables)",
            path.display()
        ));
    }
    Ok(())
}

/// Writes a project-local `taskitty.json` for a workspace that has already
/// been registered with Taskitty. This is shared by the desktop Workspaces
/// view and the token-authenticated local API so they cannot drift apart.
pub fn write_project_config(
    dir_path: &str,
    workspace_path: &str,
    replace: bool,
    author_id: Option<i64>,
    author_name: Option<&str>,
) -> Result<String, String> {
    let _guard = crate::api::REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let registry_path = registry_file();
    let mut registry = Registry::load(&registry_path);
    let project_dir = Path::new(dir_path.trim()).canonicalize().map_err(|e| format!("cannot resolve project folder: {e}"))?;
    let path = write_project_config_for_registry(
        dir_path,
        workspace_path,
        replace,
        author_id,
        author_name,
        &registry,
    )?;
    let workspace_key = canonical_path(&registry, workspace_path).ok_or("workspace is not registered")?;
    registry.project_dirs.retain(|known, _| !same_path_str(known, &workspace_key));
    registry.project_dirs.insert(workspace_key, project_dir.to_string_lossy().into_owned());
    registry.save(&registry_path)?;
    Ok(path)
}

fn write_project_config_for_registry(
    dir_path: &str,
    workspace_path: &str,
    replace: bool,
    author_id: Option<i64>,
    author_name: Option<&str>,
    registry: &Registry,
) -> Result<String, String> {
    let dir = PathBuf::from(dir_path.trim());
    if !dir.is_dir() {
        return Err(format!("not a folder: {}", dir.display()));
    }
    let workspace_path = workspace_path.trim();
    if !registry.workspaces.iter().any(|known| same_path_str(known, workspace_path)) {
        return Err("select a registered Taskitty workspace first".into());
    }

    let target = dir.join("taskitty.json");
    if target.exists() && !replace {
        return Err(format!("{} already exists (set replace to true to overwrite it)", target.display()));
    }

    let mut config = serde_json::Map::new();
    config.insert(
        "description".to_string(),
        serde_json::json!("Taskitty database for this project. Generated from the Taskitty Workspaces view."),
    );
    config.insert("databasePath".to_string(), serde_json::json!(workspace_path));
    // The member that records work for this project (CLI clients attribute new
    // tasks/comments to them when the config selected the workspace).
    if let Some(author_id) = author_id {
        config.insert("authorId".to_string(), serde_json::json!(author_id));
        if let Some(name) = author_name.map(str::trim).filter(|name| !name.is_empty()) {
            config.insert("authorName".to_string(), serde_json::json!(name));
        }
    }
    config.insert(
        "apiBaseUrl".to_string(),
        serde_json::json!(format!("http://127.0.0.1:{}", crate::api::default_port())),
    );
    config.insert("tokenFile".to_string(), serde_json::json!("%APPDATA%\\taskitty\\api-token"));
    config.insert(
        "workspaceRegistry".to_string(),
        serde_json::json!("%APPDATA%\\taskitty\\workspaces.json"),
    );
    std::fs::write(&target, format!("{}\n", serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?))
        .map_err(|e| format!("cannot write {}: {e}", target.display()))?;
    Ok(target.to_string_lossy().into_owned())
}


// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_copy_gets_a_fresh_name_and_a_full_snapshot() {
        let dir = std::env::temp_dir().join(format!("taskitty-ws-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("My Project.sqlite");
        let db = crate::db::AppDb::open(&source).unwrap();
        db.with_conn(|c| c.execute("INSERT INTO board (position, name) VALUES (0, 'Roadmap')", [])).unwrap();

        let first = copy_destination(&dir, &source);
        assert_eq!(first.file_name().unwrap(), "My_Project_copy.sqlite");
        db.with_conn(|c| Ok::<_, rusqlite::Error>(snapshot_database(c, &first))).unwrap().unwrap();
        assert_eq!(copy_destination(&dir, &source).file_name().unwrap(), "My_Project_copy_2.sqlite");

        validate_taskitty_db(&first).unwrap();
        let copy = rusqlite::Connection::open(&first).unwrap();
        let name: String = copy.query_row("SELECT name FROM board", [], |r| r.get(0)).unwrap();
        assert_eq!(name, "Roadmap");
        drop(copy);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn temp_dir() -> PathBuf {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("taskitty-ws-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn is_workspace_file_matches_known_extensions() {
        assert!(is_workspace_file("taskitty.sqlite"));
        assert!(is_workspace_file("Documentation.SQLITE"));
        assert!(is_workspace_file("old.taskitty"));
        assert!(!is_workspace_file("notes.txt"));
        assert!(!is_workspace_file("taskitty.sqlite-wal"));
    }

    #[test]
    fn scan_finds_nested_databases_and_ignores_the_rest() {
        let root = temp_dir();
        std::fs::write(root.join("a.sqlite"), b"").unwrap();
        std::fs::create_dir_all(root.join("sub/deeper")).unwrap();
        std::fs::write(root.join("sub/b.taskitty"), b"").unwrap();
        std::fs::write(root.join("sub/c.sqlite"), b"").unwrap();
        std::fs::write(root.join("sub/deeper/d.sqlite"), b"").unwrap();
        std::fs::write(root.join("readme.txt"), b"").unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        std::fs::write(root.join(".hidden/e.sqlite"), b"").unwrap();

        let found = scan_dir_for_dbs(&root).unwrap();
        let names: Vec<String> = found.iter().map(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()).collect();
        // Depth first, then name; hidden entries and non-databases excluded.
        assert_eq!(names, vec!["a.sqlite", "b.taskitty", "c.sqlite", "d.sqlite"]);

        assert!(scan_dir_for_dbs(&root.join("missing")).is_err());
    }

    #[test]
    fn list_dir_sorts_folders_first_and_exposes_parent() {
        let root = temp_dir();
        std::fs::create_dir_all(root.join("zeta")).unwrap();
        std::fs::create_dir_all(root.join("alpha")).unwrap();
        std::fs::write(root.join("b.sqlite"), b"").unwrap();
        std::fs::write(root.join("a.txt"), b"").unwrap();

        let listing = list_dir(root.to_string_lossy().as_ref()).unwrap();
        assert_eq!(listing.current, root.to_string_lossy().into_owned());
        assert!(listing.parent.is_some());
        let names: Vec<String> = listing.entries.iter().map(|e| e.name.clone()).collect();
        // Folders first (alpha before zeta), then files alphabetically.
        assert_eq!(names, vec!["alpha", "zeta", "a.txt", "b.sqlite"]);
        assert!(listing.entries[0].is_dir && !listing.entries[2].is_dir);

        let missing = list_dir(root.join("nope").to_string_lossy().as_ref());
        assert!(missing.is_err());
    }

    #[test]
    fn registry_roundtrip_and_corrupt_file_falls_back_to_empty() {
        let file = temp_dir().join("workspaces.json");

        let mut reg = Registry { workspaces: vec!["a".into(), "b".into()], active: Some("b".into()), ..Default::default() };
        reg.save(&file).unwrap();
        let loaded = Registry::load(&file);
        assert_eq!(loaded.workspaces, vec!["a", "b"]);
        assert_eq!(loaded.active.as_deref(), Some("b"));

        std::fs::write(&file, "{ not json").unwrap();
        let broken = Registry::load(&file);
        assert!(broken.workspaces.is_empty() && broken.active.is_none());

        // Missing file behaves like an empty registry.
        let absent = temp_dir().join("nope.json");
        assert!(Registry::load(&absent).workspaces.is_empty());
    }

    #[test]
    fn seed_puts_default_first_and_adopts_folder_databases() {
        let dir = temp_dir();
        std::fs::write(dir.join("Documentation.sqlite"), b"").unwrap();
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        std::fs::write(dir.join("nested/deep.sqlite"), b"").unwrap(); // top level only
        std::fs::write(dir.join(".hidden.sqlite"), b"").unwrap();

        let mut reg = Registry { workspaces: vec![], active: None, ..Default::default() };
        assert!(seed(&mut reg, &[dir.clone()]));
        assert_eq!(reg.workspaces[0], default_db_path().to_string_lossy().into_owned());
        assert!(reg.workspaces.iter().any(|p| p.ends_with("Documentation.sqlite")));
        // Nested and hidden files are not adopted by the startup scan.
        assert!(!reg.workspaces.iter().any(|p| p.ends_with("deep.sqlite")));
        assert!(!reg.workspaces.iter().any(|p| p.ends_with(".hidden.sqlite")));

        // Second seed with the same state changes nothing (idempotent).
        let mut reg2 = reg.clone();
        assert!(!seed(&mut reg2, &[dir]));
    }

    #[test]
    fn sanitize_workspace_name_strips_unsafe_characters() {
        assert_eq!(sanitize_workspace_name("My Project"), "My_Project");
        assert_eq!(sanitize_workspace_name("../../etc/passwd"), "etc_passwd");
        assert_eq!(sanitize_workspace_name(".hidden."), "hidden");
        assert_eq!(sanitize_workspace_name("a-b_c.d"), "a-b_c.d");
        assert_eq!(sanitize_workspace_name("   "), "workspace");
        assert_eq!(sanitize_workspace_name(""), "workspace");
    }

    #[test]
    fn validate_accepts_taskitty_databases_and_rejects_others() {
        let dir = temp_dir();

        // A database built from the preserved Unity DDL is a workspace.
        let good = dir.join("good.sqlite");
        crate::db::AppDb::open(&good).unwrap();
        assert!(validate_taskitty_db(&good).is_ok());

        // An arbitrary SQLite file without Taskitty tables is rejected.
        let bad = dir.join("foreign.sqlite");
        {
            let conn = rusqlite::Connection::open(&bad).unwrap();
            conn.execute_batch("CREATE TABLE users (id INTEGER PRIMARY KEY);").unwrap();
        }
        let msg = validate_taskitty_db(&bad).unwrap_err();
        assert!(msg.contains("not a Taskitty workspace database"), "{msg}");

        // Missing files are rejected too.
        assert!(validate_taskitty_db(&dir.join("missing.sqlite")).is_err());
    }

    #[test]
    fn project_config_requires_registered_workspace_and_explicit_replacement() {
        let dir = temp_dir();
        let registry = Registry {
            workspaces: vec!["C:\\Taskitty\\Project.sqlite".into()],
            active: None,
            ..Default::default()
        };
        let workspace = "C:\\Taskitty\\Project.sqlite";

        let path = write_project_config_for_registry(
            dir.to_string_lossy().as_ref(),
            workspace,
            false,
            Some(1),
            Some("Rainer"),
            &registry,
        )
        .unwrap();
        let config: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(config["databasePath"], workspace);
        assert!(config.get("boardId").is_none());
        assert!(config.get("boardName").is_none());
        assert_eq!(config["authorId"], 1);
        assert_eq!(config["authorName"], "Rainer");

        let exists = write_project_config_for_registry(
            dir.to_string_lossy().as_ref(), workspace, false, None, None, &registry,
        ).unwrap_err();
        assert!(exists.contains("set replace to true"));
        write_project_config_for_registry(
            dir.to_string_lossy().as_ref(), workspace, true, None, None, &registry,
        ).unwrap();
        let replaced: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(replaced.get("boardId").is_none());
        assert!(replaced.get("authorId").is_none());

        let unregistered = write_project_config_for_registry(
            dir.to_string_lossy().as_ref(), "C:\\other.sqlite", true, None, None, &registry,
        ).unwrap_err();
        assert!(unregistered.contains("registered"));
    }

    #[test]
    fn group_lifecycle_create_rename_delete() {
        let mut reg = Registry::default();
        reg.workspaces.push("C:\\data\\a.sqlite".into());

        // Create: ids start at 1, names are trimmed.
        let g1 = create_group(&mut reg, "  Work  ", None).unwrap();
        assert_eq!((g1.id, g1.name.as_str()), (1, "Work"));
        let dup = create_group(&mut reg, "work", None);
        assert!(dup.unwrap_err().contains("already exists"));
        assert!(create_group(&mut reg, "   ", None).unwrap_err().contains("empty"));

        // Rename: keeps the id and rejects duplicates.
        let renamed = rename_group(&mut reg, 1, "Projects").unwrap();
        assert_eq!((renamed.id, renamed.name.as_str()), (1, "Projects"));
        assert!(rename_group(&mut reg, 99, "X").is_err());

        // Delete: unknown ids fail.
        assert!(delete_group(&mut reg, 42).unwrap_err().contains("no workspace group"));
        delete_group(&mut reg, 1).unwrap();
        assert!(reg.groups.is_empty() && reg.group_of.is_empty());
    }

    #[test]
    fn assign_workspace_tracks_groups_and_ungroups() {
        let mut reg = Registry::default();
        reg.workspaces.push("C:\\data\\a.sqlite".into());
        reg.workspaces.push("C:\\data\\b.sqlite".into());
        create_group(&mut reg, "Work", None).unwrap(); // id 1
        create_group(&mut reg, "Home", None).unwrap(); // id 2

        assert!(assign_workspace(&mut reg, "C:\\nope.sqlite", Some(1)).is_err());
        assert!(assign_workspace(&mut reg, "C:\\data\\a.sqlite", Some(7)).is_err());

        assign_workspace(&mut reg, "c:\\data\\A.SQLITE", Some(1)).unwrap(); // case-insensitive match
        assert_eq!(group_id_for(&reg, "C:\\data\\a.sqlite"), Some(1));
        assert_eq!(group_id_for(&reg, "C:\\data\\b.sqlite"), None);

        // Reassign to another group.
        assign_workspace(&mut reg, "C:\\data\\a.sqlite", Some(2)).unwrap();
        assert_eq!(group_id_for(&reg, "C:\\data\\a.sqlite"), Some(2));

        // Ungroup again; other workspaces keep their groups.
        assign_workspace(&mut reg, "C:\\data\\b.sqlite", Some(1)).unwrap();
        assign_workspace(&mut reg, "C:\\data\\a.sqlite", None).unwrap();
        assert_eq!(group_id_for(&reg, "C:\\data\\a.sqlite"), None);
        assert_eq!(group_id_for(&reg, "C:\\data\\b.sqlite"), Some(1));

        // Deleting a group ungroups its members but keeps the workspaces.
        delete_group(&mut reg, 1).unwrap();
        assert_eq!(group_id_for(&reg, "C:\\data\\b.sqlite"), None);
        assert_eq!(reg.workspaces.len(), 2);
    }

    #[test]
    fn registry_backfills_missing_group_fields_from_old_files() {
        let file = temp_dir().join("old-workspaces.json");
        // A pre-groups registry: no `groups` / `groupOf` keys at all.
        std::fs::write(&file, r#"{"workspaces":["C:\\data\\a.sqlite"],"active":"C:\\data\\a.sqlite"}"#).unwrap();

        let mut reg = Registry::load(&file);
        assert_eq!(reg.workspaces, vec!["C:\\data\\a.sqlite".to_string()]);
        assert!(reg.groups.is_empty());
        assert!(reg.group_of.is_empty());

        // Saving again round-trips the new fields.
        create_group(&mut reg, "Work", None).unwrap();
        assign_workspace(&mut reg, "C:\\data\\a.sqlite", Some(1)).unwrap();
        reg.save(&file).unwrap();
        let back = Registry::load(&file);
        assert_eq!(back.groups.len(), 1);
        assert_eq!(group_id_for(&back, "C:\\data\\a.sqlite"), Some(1));
    }

    #[test]
    fn entry_for_carries_group_and_alias() {
        let mut reg = Registry::default();
        reg.workspaces.push("C:\\data\\a.sqlite".into());
        create_group(&mut reg, "Work", None).unwrap();
        assign_workspace(&mut reg, "C:\\data\\a.sqlite", Some(1)).unwrap();
        reg.backfill_aliases();

        let with_group = entry_for(&reg, "C:\\data\\a.sqlite", Path::new("C:\\data\\other.sqlite"));
        assert_eq!(with_group.group_id, Some(1));
        assert_eq!(with_group.alias, "a");
        // Unregistered paths still produce a row (ungrouped, fallback alias).
        let ungrouped = entry_for(&reg, "C:\\data\\b.sqlite", Path::new("C:\\data\\other.sqlite"));
        assert_eq!(ungrouped.group_id, None);
    }

    #[test]
    fn online_source_mapping_survives_conversion_until_remote_delete() {
        let source = "C:\\data\\local.sqlite";
        let mut registry = Registry::default();
        remember_online_source(&mut registry, "remote-1", source);

        assert_eq!(take_online_source(&mut registry, "remote-1").as_deref(), Some(source));
        assert!(take_online_source(&mut registry, "remote-1").is_none());
    }

    #[test]
    fn promoting_retired_cache_keeps_recovery_copy_and_transfers_metadata() {
        let cache = "C:\\data\\online-workspaces\\remote-1.sqlite";
        let local = "C:\\data\\Taskitty-Rust.sqlite";
        let mut reg = Registry { workspaces: vec![cache.into()], ..Default::default() };
        let group = create_group(&mut reg, "Studio", None).unwrap();
        set_display_name(&mut reg, cache, "Shared planning").unwrap();
        set_favorite(&mut reg, cache, true).unwrap();
        assign_workspace(&mut reg, cache, Some(group.id)).unwrap();
        reg.project_dirs.insert(cache.into(), "C:\\code\\taskitty-rust".into());

        promote_online_cache_to_local(&mut reg, cache, local, "Taskitty-Rust").unwrap();

        assert!(!reg.workspaces.iter().any(|path| same_path_str(path, cache)));
        assert!(reg.suppressed.iter().any(|path| same_path_str(path, cache)));
        assert!(reg.workspaces.iter().any(|path| same_path_str(path, local)));
        assert_eq!(entry_for(&reg, local, Path::new(local)).name, "Taskitty-Rust");
        assert!(is_favorite(&reg, local));
        assert_eq!(group_id_for(&reg, local), Some(group.id));
        assert_eq!(reg.project_dirs.get(local).map(String::as_str), Some("C:\\code\\taskitty-rust"));
    }

    #[test]
    fn online_cache_uses_service_name_and_conversion_unregisters_source() {
        let source = "C:\\data\\local.sqlite";
        let cache = "C:\\data\\online-workspaces\\11111111-1111-1111-1111-111111111111.sqlite";
        let mut reg = Registry { workspaces: vec![source.into(), cache.into()], ..Default::default() };
        let group = create_group(&mut reg, "Studio", None).unwrap();
        assign_workspace(&mut reg, source, Some(group.id)).unwrap();
        set_favorite(&mut reg, source, true).unwrap();

        set_display_name(&mut reg, cache, "Studio planning").unwrap();
        if is_favorite(&reg, source) { set_favorite(&mut reg, cache, true).unwrap(); }
        if let Some(group_id) = group_id_for(&reg, source) { assign_workspace(&mut reg, cache, Some(group_id)).unwrap(); }
        suppress_workspace(&mut reg, source);

        assert_eq!(entry_for(&reg, cache, Path::new(cache)).name, "Studio planning");
        assert!(is_favorite(&reg, cache));
        assert_eq!(group_id_for(&reg, cache), Some(group.id));
        assert!(!reg.workspaces.iter().any(|path| same_path_str(path, source)));
        assert!(reg.suppressed.iter().any(|path| same_path_str(path, source)));
        assert!(reg.workspaces.iter().any(|path| same_path_str(path, cache)));
    }

    #[test]
    fn alias_from_name_slugifies_display_names() {
        assert_eq!(alias_from_name("URage").as_deref(), Some("urage"));
        assert_eq!(alias_from_name("My Project!").as_deref(), Some("my-project"));
        assert_eq!(alias_from_name("a--b  c").as_deref(), Some("a-b-c"));
        assert_eq!(alias_from_name("Taskitty-Rust").as_deref(), Some("taskitty-rust"));
        // Nothing usable remains → None (callers pick a fallback).
        assert_eq!(alias_from_name("..."), None);
        assert_eq!(alias_from_name("   "), None);
    }

    #[test]
    fn group_alias_is_unique_and_stable_across_renames() {
        let mut reg = Registry::default();
        let g1 = create_group(&mut reg, "Work", None).unwrap();
        assert_eq!(g1.alias, "work");
        // Same slug from a differently-spelled name gets the -2 suffix.
        let g2 = create_group(&mut reg, "Work 2", None).unwrap();
        assert_eq!(g2.alias, "work-2");
        let g3 = create_group(&mut reg, "Work-2", None).unwrap();
        assert_eq!(g3.alias, "work-2-2");

        // Renaming never changes the alias — that is what keeps refs stable.
        rename_group(&mut reg, g1.id, "Renamed Projects").unwrap();
        let renamed = reg.groups.iter().find(|g| g.id == g1.id).unwrap();
        assert_eq!(renamed.name.as_str(), "Renamed Projects");
        assert_eq!(renamed.alias, "work");

        // A name with no slug-usable characters falls back to group-<id>.
        let g4 = create_group(&mut reg, "!!!", None).unwrap();
        assert_eq!(g4.alias, format!("group-{}", g4.id));
    }

    #[test]
    fn groups_nest_as_folders_with_parent_validation() {
        let mut reg = Registry::default();
        reg.workspaces.push("C:\\\\data\\\\a.sqlite".into());
        reg.workspaces.push("C:\\\\data\\\\b.sqlite".into());

        // Top-level folders.
        let work = create_group(&mut reg, "Work", None).unwrap();
        let home = create_group(&mut reg, "Home", None).unwrap();

        // A subfolder under "Work".
        let web = create_group(&mut reg, "Web", Some(work.id)).unwrap();
        assert_eq!(web.parent_id, Some(work.id));

        // Same name is allowed under a different parent (per-parent uniqueness).
        let web2 = create_group(&mut reg, "Web", Some(home.id)).unwrap();
        assert_eq!(web2.parent_id, Some(home.id));
        assert_ne!(web.id, web2.id); // distinct ids, same name, different parents

        // Duplicate name under the SAME parent is rejected.
        let dup = create_group(&mut reg, "web", Some(work.id));
        assert!(dup.unwrap_err().contains("already exists"));

        // A subfolder under a nonexistent parent is rejected.
        let bad = create_group(&mut reg, "X", Some(999));
        assert!(bad.unwrap_err().contains("no workspace group"));

        // A deeper subfolder.
        let sub = create_group(&mut reg, "Sub", Some(work.id)).unwrap();

        // Moving a folder under itself or one of its subfolders is rejected.
        assert!(move_group(&mut reg, work.id, Some(web.id)).is_err()); // web is a descendant
        assert!(move_group(&mut reg, work.id, Some(sub.id)).is_err()); // sub is a descendant
        assert!(move_group(&mut reg, work.id, Some(work.id)).is_err()); // itself
        assert!(move_group(&mut reg, work.id, Some(999)).is_err()); // unknown parent

        // Move a folder to a new parent (and back to top level).
        move_group(&mut reg, web.id, Some(home.id)).unwrap();
        assert_eq!(reg.groups.iter().find(|g| g.id == web.id).unwrap().parent_id, Some(home.id));
        move_group(&mut reg, web.id, None).unwrap();
        assert_eq!(reg.groups.iter().find(|g| g.id == web.id).unwrap().parent_id, None);

        // Deleting a folder cascades to its subfolders and ungroups all members.
        assign_workspace(&mut reg, "C:\\\\data\\\\a.sqlite", Some(work.id)).unwrap();
        assign_workspace(&mut reg, "C:\\\\data\\\\b.sqlite", Some(sub.id)).unwrap();
        delete_group(&mut reg, work.id).unwrap();
        assert!(reg.groups.iter().all(|g| g.id != work.id && g.id != sub.id));
        assert_eq!(group_id_for(&reg, "C:\\\\data\\\\a.sqlite"), None);
        assert_eq!(group_id_for(&reg, "C:\\\\data\\\\b.sqlite"), None);
        assert_eq!(reg.workspaces.len(), 2); // workspaces stay registered
    }

    #[test]
    fn registry_backfills_aliases_for_old_files_and_persists_them() {
        let file = temp_dir().join("old-aliases.json");
        // A pre-alias registry: workspaces + two same-named groups, no alias fields anywhere.
        std::fs::write(
            &file,
            r#"{"workspaces":["C:\\data\\a.sqlite","D:\\other\\b.taskitty"],"groups":[{"id":1,"name":"My Group"},{"id":2,"name":"my group"}]}"#,
        )
        .unwrap();

        let mut reg = Registry::load(&file);
        assert_eq!(alias_for(&reg, "C:\\data\\a.sqlite").as_deref(), Some("a"));
        assert_eq!(alias_for(&reg, "D:\\other\\b.taskitty").as_deref(), Some("b"));
        // Duplicate display names get deterministic collision suffixes in registry order.
        assert_eq!(reg.groups[0].alias.as_str(), "my-group");
        assert_eq!(reg.groups[1].alias.as_str(), "my-group-2");

        // Saving persists the derived aliases; a reload keeps them (stable).
        reg.save(&file).unwrap();
        let mut back = Registry::load(&file);
        assert_eq!(back.aliases, reg.aliases);
        assert_eq!(back.groups[0].alias.as_str(), "my-group");
        assert_eq!(back.groups[1].alias.as_str(), "my-group-2");

        // Renaming a group afterwards does not touch its alias.
        rename_group(&mut back, 1, "Totally Different").unwrap();
        assert_eq!(back.groups[0].alias.as_str(), "my-group");
    }

    #[test]
    fn workspace_alias_collisions_get_suffixed_in_registry_order() {
        let mut reg = Registry::default();
        // Same file stem in two different folders → same display name.
        reg.workspaces.push("C:\\one\\a.sqlite".into());
        reg.workspaces.push("D:\\two\\a.sqlite".into());
        reg.backfill_aliases();

        assert_eq!(alias_for(&reg, "C:\\one\\a.sqlite").as_deref(), Some("a"));
        assert_eq!(alias_for(&reg, "D:\\two\\a.sqlite").as_deref(), Some("a-2"));

        // Forgetting a workspace frees its alias entry.
        forget_alias(&mut reg, "C:\\one\\a.sqlite");
        assert_eq!(alias_for(&reg, "c:\\ONE\\A.SQLITE"), None);
    }
    #[test]
    fn batch_create_from_dir_creates_registers_and_skips_duplicates() {
        let root = temp_dir();
        let assets = root.join("assets");
        std::fs::create_dir_all(assets.join("Alpha")).unwrap();
        std::fs::create_dir_all(assets.join("beta")).unwrap();
        std::fs::create_dir_all(assets.join(".hidden")).unwrap(); // hidden folders are ignored
        std::fs::write(assets.join("notes.txt"), b"not a folder").unwrap();

        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let reg_file = root.join("workspaces.json");

        // Pre-register one workspace whose name collides with "beta" case-insensitively.
        let mut reg = Registry::default();
        reg.workspaces.push(data.join("BETA.sqlite").to_string_lossy().into_owned());
        std::fs::write(data.join("BETA.sqlite"), b"x").unwrap(); // content irrelevant: skipped before validation
        reg.save(&reg_file).unwrap();

        let outcomes = create_workspaces_from_dir_in(&assets, &data, &reg_file, None, None).unwrap();
        assert_eq!(outcomes.len(), 2); // hidden folder and plain file are ignored
        assert_eq!((outcomes[0].name.as_str(), outcomes[0].status), ("Alpha", "created"));
        assert_eq!((outcomes[1].name.as_str(), outcomes[1].status), ("beta", "skipped"));
        assert!(data.join("Alpha.sqlite").is_file());

        let reg = Registry::load(&reg_file);
        assert_eq!(reg.workspaces.len(), 2);
        // The fresh workspace got a backfilled stable alias.
        assert!(alias_for(&reg, &data.join("Alpha.sqlite").to_string_lossy()).is_some());

        // Rerun on the same folder: everything is skipped (idempotent).
        let again = create_workspaces_from_dir_in(&assets, &data, &reg_file, None, None).unwrap();
        assert!(again.iter().all(|o| o.status == "skipped"));
    }

    #[test]
    fn batch_create_from_dir_assigns_group_and_validates_up_front() {
        let root = temp_dir();
        let assets = root.join("assets");
        std::fs::create_dir_all(assets.join("One")).unwrap();
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let reg_file = root.join("workspaces.json");

        let mut reg = Registry::default();
        let group = create_group(&mut reg, "Unity Assets", None).unwrap();
        assert_eq!(group.alias, "unity-assets");
        reg.save(&reg_file).unwrap();

        // The alias accepts the bare form and the #tk: ref prefix (case-insensitive).
        let outcomes = create_workspaces_from_dir_in(&assets, &data, &reg_file, None, Some("unity-assets")).unwrap();
        assert_eq!(outcomes[0].status, "created"); // first run creates; later runs skip
        let again = create_workspaces_from_dir_in(&assets, &data, &reg_file, None, Some("#tk:workspacegroup:UNITY-ASSETS")).unwrap();
        assert_eq!(again[0].status, "skipped");
        let reg = Registry::load(&reg_file);
        assert_eq!(group_id_for(&reg, &data.join("One.sqlite").to_string_lossy()), Some(group.id));

        // An unknown alias aborts before anything is created.
        std::fs::create_dir_all(assets.join("Two")).unwrap();
        let err = create_workspaces_from_dir_in(&assets, &data, &reg_file, None, Some("nope")).unwrap_err();
        assert!(err.contains("alias"));
        assert!(!data.join("Two.sqlite").exists());

        // Passing both an id and an alias is rejected.
        let err = create_workspaces_from_dir_in(&assets, &data, &reg_file, Some(group.id), Some("unity-assets")).unwrap_err();
        assert!(err.contains("not both"));
    }

    #[test]
    fn batch_create_from_dir_fails_on_invalid_existing_file() {
        let root = temp_dir();
        let assets = root.join("assets");
        std::fs::create_dir_all(assets.join("Broken")).unwrap();
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        // An unregistered file with the target name that is NOT a Taskitty database.
        std::fs::write(data.join("Broken.sqlite"), b"definitely not sqlite").unwrap();
        let reg_file = root.join("workspaces.json");

        let outcomes = create_workspaces_from_dir_in(&assets, &data, &reg_file, None, None).unwrap();
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].status, "failed");
        assert!(outcomes[0].detail.is_some());

        let reg = Registry::load(&reg_file);
        assert!(reg.workspaces.iter().all(|p| !same_path_str(p, &data.join("Broken.sqlite").to_string_lossy())));
    }

    #[test]
    fn favorite_roundtrip_and_legacy_files_backfill_empty() {
        let root = temp_dir();
        let file = root.join("workspaces.json");
        let db_a = root.join("a.sqlite").to_string_lossy().into_owned();
        let db_b = root.join("b.sqlite").to_string_lossy().into_owned();

        // A registry saved before favorites existed must load with an empty set.
        std::fs::write(&file, format!(r#"{{"workspaces":[{db_a:?},{db_b:?}]}}"#)).unwrap();
        let mut reg = Registry::load(&file);
        assert!(reg.favorites.is_empty());

        // Pin one workspace; the flag survives a save/load roundtrip.
        set_favorite(&mut reg, &db_a, true).unwrap();
        reg.save(&file).unwrap();
        let reloaded = Registry::load(&file);
        assert!(is_favorite(&reloaded, &db_a));
        assert!(!is_favorite(&reloaded, &db_b));

        // entry_for carries the flag; unpinning clears it.
        let active = PathBuf::from(&db_b);
        assert!(entry_for(&reloaded, &db_a, &active).favorite);
        assert!(!entry_for(&reloaded, &db_b, &active).favorite);
        set_favorite(&mut reg, &db_a, false).unwrap();
        assert!(!is_favorite(&reg, &db_a));
    }

    #[test]
    fn toggle_favorite_requires_registered_workspace_and_flips_state() {
        let root = temp_dir();
        let file = root.join("workspaces.json");
        let db_a = root.join("a.sqlite").to_string_lossy().into_owned();
        let mut reg = Registry::load(&file);

        assert!(toggle_favorite(&mut reg, &root.join("missing.sqlite").to_string_lossy())
            .is_err());

        reg.workspaces.push(db_a.clone());
        assert_eq!(toggle_favorite(&mut reg, &db_a).unwrap(), true);
        assert!(reg.favorites.iter().any(|f| same_path_str(f, &db_a)));
        assert_eq!(toggle_favorite(&mut reg, &db_a).unwrap(), false);
        assert!(reg.favorites.is_empty());

        // The flag is stored under the registry's own spelling of the path.
        set_favorite(&mut reg, &db_a, true).unwrap();
        assert!(reg.favorites.contains(&db_a));
    }

    #[test]
    fn legacy_group_json_deserializes_without_style_fields() {
        let json = r#"[{"id":1,"name":"Games","alias":"games","parent_id":null}]"#;
        let groups: Vec<WorkspaceGroup> = serde_json::from_str(json).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].icon, None);
        assert_eq!(groups[0].color, None);

        // A registry saved before icon/color existed roundtrips unchanged.
        let file = temp_dir().join("workspaces.json");
        std::fs::write(&file, r#"{"workspaces":[],"active":null,"aliases":{},"favorites":[],"groups":[{"id":1,"name":"Games","alias":"games","parent_id":null}]}"#).unwrap();
        let reg = Registry::load(&file);
        assert_eq!(reg.groups.len(), 1);
        assert_eq!(reg.groups[0].icon, None);
        assert_eq!(reg.groups[0].color, None);
    }

    #[test]
    fn set_group_style_sets_clears_and_validates() {
        let mut reg = Registry::default();
        let g = create_group(&mut reg, "Games", None).unwrap();

        // Set both fields; the color is normalized to lowercase.
        let styled = set_group_style(&mut reg, g.id, Some("🎮"), Some("#FF8800")).unwrap();
        assert_eq!(styled.icon.as_deref(), Some("🎮"));
        assert_eq!(styled.color.as_deref(), Some("#ff8800"));

        // None leaves a field untouched.
        let kept = set_group_style(&mut reg, g.id, None, Some("#123456")).unwrap();
        assert_eq!(kept.icon.as_deref(), Some("🎮"));
        assert_eq!(kept.color.as_deref(), Some("#123456"));

        // Empty strings clear the fields.
        let cleared = set_group_style(&mut reg, g.id, Some(""), Some("")).unwrap();
        assert_eq!(cleared.icon, None);
        assert_eq!(cleared.color, None);

        // Invalid values are rejected without touching the group.
        assert!(set_group_style(&mut reg, g.id, Some(&"x".repeat(17)), None).is_err());
        assert!(set_group_style(&mut reg, g.id, None, Some("#12345")).is_err());
        assert!(set_group_style(&mut reg, g.id, None, Some("red")).is_err());
        let untouched = set_group_style(&mut reg, g.id, None, None).unwrap();
        assert_eq!(untouched.icon, None);
        assert_eq!(untouched.color, None);

        // Unknown id errors.
        assert!(set_group_style(&mut reg, 999, Some("🎮"), None).is_err());
    }
}

