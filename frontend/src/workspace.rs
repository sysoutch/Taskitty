//! Workspaces manager: switch between Taskitty database files, create new ones
//! and register existing `.sqlite` / `.taskitty` databases through an in-app
//! folder browser (`list_dir` — the backend exposes no native dialogs).

use std::collections::HashSet;
use std::sync::OnceLock;

use leptos::prelude::*;
use lucide_leptos::{ChevronRight, Copy, Database, Download, Folder, Palette, Pencil, Star, Trash2, X};
use wasm_bindgen::JsCast;

use crate::app::{self, AppModel};
use crate::ipc;

/// Loads one folder for the "add existing" browser (clears any selection). A
/// stale response (the user navigated meanwhile) is dropped.
async fn load_folder(
    m: AppModel,
    browse_path: RwSignal<String>,
    listing: RwSignal<Option<ipc::DirListing>>,
    picked: RwSignal<String>,
) {
    // The Workspaces view may have been left while this ran (it is started
    // after another request): its state is disposed then, and plain reads or
    // writes would abort the app. `try_*` simply does nothing in that case.
    let Some(dir) = browse_path.try_get_untracked() else { return };
    match ipc::list_dir(dir.clone()).await {
        Ok(l) if browse_path.try_get_untracked().as_ref() == Some(&dir) => {
            picked.try_set(String::new());
            listing.try_set(Some(l));
        }
        Ok(_) => {} // stale response — the user navigated in the meantime
        Err(e) => app::set_status(m, format!("cannot open folder: {e}")),
    }
}

/// Navigates the browser to `dir`, leaving any recursive-scan results view.
async fn navigate(
    m: AppModel,
    dir: String,
    browse_path: RwSignal<String>,
    listing: RwSignal<Option<ipc::DirListing>>,
    scan_mode: RwSignal<bool>,
    picked: RwSignal<String>,
) {
    browse_path.set(dir);
    scan_mode.set(false);
    load_folder(m, browse_path, listing, picked).await;
}

/// Runs the optional recursive scan for `.sqlite` / `.taskitty` files.
async fn run_scan(
    m: AppModel,
    dir: String,
    scan_mode: RwSignal<bool>,
    scan_results: RwSignal<Vec<String>>,
) {
    match ipc::scan_dir_for_dbs(dir).await {
        Ok(found) => {
            scan_mode.set(true);
            scan_results.set(found);
        }
        Err(e) => app::set_status(m, format!("cannot scan folder: {e}")),
    }
}

/// Goes up one folder from wherever the browser currently is.
async fn go_up(
    m: AppModel,
    browse_path: RwSignal<String>,
    listing: RwSignal<Option<ipc::DirListing>>,
    scan_mode: RwSignal<bool>,
    picked: RwSignal<String>,
) {
    if let Some(parent) = listing.get().and_then(|l| l.parent) {
        navigate(m, parent, browse_path, listing, scan_mode, picked).await;
    }
}

/// Reloads the folder currently shown in the browser (exits scan view first).
async fn reload_current(
    m: AppModel,
    browse_path: RwSignal<String>,
    listing: RwSignal<Option<ipc::DirListing>>,
    scan_mode: RwSignal<bool>,
    picked: RwSignal<String>,
) {
    scan_mode.set(false);
    load_folder(m, browse_path, listing, picked).await;
}

/// Validates and submits the "new workspace" name input.
async fn submit_new(m: AppModel, name_input: RwSignal<String>) {
    let n = name_input.get().trim().to_string();
    if n.is_empty() {
        return;
    }
    name_input.set(String::new());
    app::create_and_open_workspace(m, n).await;
}

/// Validates and submits the "new group" name input (top-level folder).
async fn submit_new_group(m: AppModel, name_input: RwSignal<String>) {
    let n = name_input.get().trim().to_string();
    if n.is_empty() {
        return;
    }
    name_input.set(String::new());
    app::create_group_flow(m, n, None).await;
}

/// Writes a project-local automation config only after an explicit overwrite
/// confirmation. The active registered workspace is the source of truth; the
/// folder comes from the same user-navigated browser used for database import.
async fn write_project_config_flow(m: AppModel, dir: String, author: Option<(i64, String)>) {
    let Some(workspace) = m
        .workspaces
        .get_untracked()
        .into_iter()
        .find(|entry| entry.active)
    else {
        app::set_status(m, "choose a workspace before creating project config");
        return;
    };
    let target = format!(
        "{}{}taskitty.json",
        dir.trim_end_matches(['/', '\\']),
        std::path::MAIN_SEPARATOR
    );
    let author_note = match &author {
        Some((_, name)) => format!(" and record “{name}” as the default author"),
        None => String::new(),
    };

    let confirmed = web_sys::window()
        .and_then(|window| window.confirm_with_message(&format!("Create or replace {target}? It will point this project at workspace “{}”{author_note}.", workspace.name)).ok())
        .unwrap_or(false);
    if !confirmed {
        return;
    }
    let (author_id, author_name) = match &author {
        Some((id, name)) => (Some(*id), Some(name.clone())),
        None => (None, None),
    };
    match ipc::write_project_config(dir, workspace.path, true, author_id, author_name).await {
        Ok(path) => app::set_status(m, format!("project config saved: {path}")),
        Err(error) => app::set_status(m, format!("cannot save project config: {error}")),
    }
}

/// Creates one workspace per immediate subfolder of `dir` and stores the
/// structured outcomes in `results`; refreshes the lists afterwards so the new
/// rows (and their group assignment) appear right away.
async fn run_batch_create(
    m: AppModel,
    dir: String,
    group_id: Option<i64>,
    results: RwSignal<Option<Vec<ipc::BatchOutcome>>>,
) {
    match ipc::create_workspaces_from_dir(dir.clone(), group_id).await {
        Ok(outcomes) => {
            let created = outcomes.iter().filter(|o| o.status == "created").count();
            let failed = outcomes.iter().filter(|o| o.status == "failed").count();
            app::refresh_workspaces(m).await;
            results.set(Some(outcomes));
            if created > 0 && failed == 0 {
                app::set_status(
                    m,
                    format!("created {created} workspace(s) from subfolders of {dir}"),
                );
            } else if created > 0 {
                app::set_status(m, format!("created {created}, {failed} failed — see the results below the folder browser"));
            } else if failed == 0 {
                app::set_status(
                    m,
                    "no new workspaces to create — every subfolder is already registered",
                );
            } else {
                app::set_status(
                    m,
                    format!("batch create failed for {failed} subfolder(s) of {dir}"),
                );
            }
        }
        Err(e) => app::set_status(m, format!("cannot batch-create workspaces: {e}")),
    }
}

/// File-name part of a (possibly Windows-style) path.
fn base_name(p: &str) -> String {
    p.rsplit(['/', '\\']).next().unwrap_or_default().to_string()
}

/// True for the database extensions the backend treats as workspaces.
fn is_db_file(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".sqlite") || lower.ends_with(".taskitty")
}

/// Is `ancestor_id` an ancestor of `descendant_id` (walking up the `parent_id`
/// chain)? Returns true for the group itself as well, so it doubles as a
/// "self or descendant" check.
fn is_ancestor_of(groups: &[ipc::WorkspaceGroup], ancestor_id: i64, descendant_id: i64) -> bool {
    let mut current = descendant_id;
    loop {
        match groups.iter().find(|g| g.id == current) {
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

/// Display path of a folder, walking up to the root (e.g. "Work / Web").
pub fn group_path(groups: &[ipc::WorkspaceGroup], id: i64) -> String {
    let mut path = Vec::new();
    let mut current = id;
    loop {
        match groups.iter().find(|g| g.id == current) {
            None => break,
            Some(g) => {
                path.push(g.name.clone());
                match g.parent_id {
                    None => break,
                    Some(parent) => current = parent,
                }
            }
        }
    }
    path.reverse();
    path.join(" / ")
}

/// Group ids currently collapsed in the Workspaces view (default: expanded).
/// Kept app-wide so expand/collapse survives the list rebuild that follows any
/// workspace/group data change. Must be created before mounting (see
/// [`init_collapsed_groups`]) so the signal has no reactive owner and is never
/// disposed with a transient view node.
fn collapsed_groups() -> &'static RwSignal<HashSet<i64>> {
    static COLLAPSED: OnceLock<RwSignal<HashSet<i64>>> = OnceLock::new();
    COLLAPSED.get_or_init(|| RwSignal::new(HashSet::new()))
}

/// Creates the app-lifetime collapse-state signal outside any reactive context.
/// Called from `main` before mounting so the signal is owned by nothing and
/// cannot be disposed when views rebuild or unmount.
pub fn init_collapsed_groups() {
    let _ = collapsed_groups();
}

/// Toggles the expand/collapse state of one workspace group.
fn toggle_group_collapsed(id: i64) {
    let collapsed = collapsed_groups();
    let mut next = collapsed.get_untracked().clone();
    if !next.remove(&id) {
        next.insert(id);
    }
    collapsed.set(next);
}

/// One row of the known-workspaces list. The parent rebuilds rows whenever
/// `m.workspaces` changes, so plain (non-reactive) data from `w` is enough.
fn ws_row(m: AppModel, w: ipc::WorkspaceEntry, groups: Vec<ipc::WorkspaceGroup>) -> impl IntoView {
    let row_class = if w.active { "ws-row active" } else { "ws-row" };
    let name = w.name.clone();
    let path_label = w.path.clone();
    let open_title = format!("Open {}", w.path);
    let open_path = w.path.clone(); // captured by the open handler
    let assign_path = w.path.clone(); // captured by the group picker
    let remove_path = assign_path.clone(); // for the remove button (the picker closure moves `assign_path`)
    let current_group = w.group_id; // Copy: drives the select's value
    let is_default = w.default;
    let alias = w.alias.clone();
    // Stable ref token shown under the path (survives renames and duplicate names).
    let ref_token = if alias.is_empty() {
        view! {}.into_any()
    } else {
        let token = format!("#tk:workspace:{alias}");
        view! { <code class="ws-ref-token" title="Stable reference token (survives renames)">{token}</code> }.into_any()
    };
    // Group picker: "" = ungrouped; options come from the current group list.
    let group_select = view! {
        <select class="ws-group-select" title="Move to a group (or leave ungrouped)"
            prop:value=move || current_group.map(|id| id.to_string()).unwrap_or_default()
            on:change=move |ev| {
                let raw = app::event_target_value(&ev);
                let gid = if raw.is_empty() { None } else { raw.parse::<i64>().ok() };
                let p = assign_path.clone();
                leptos::task::spawn_local(async move { app::assign_workspace_to_group_flow(m, p, gid).await });
            }>
            <option value="">{"(no group)"}</option>
            { groups.iter().map(|g| view! { <option value=g.id.to_string()>{group_path(&groups, g.id)}</option> }).collect::<Vec<_>>() }
        </select>
    };
    // Card 189: star button — pin/unpin the workspace as a favorite (pinned at top).
    let fav_path = w.path.clone();
    let is_favorite = w.favorite;
    let m_fav = m.clone();
    let name_fav = name.clone();
    let star_button = view! {
        <button class=if is_favorite { "icon-btn ws-fav on" } else { "icon-btn ws-fav" }
            title=if is_favorite { "Unpin from favorites".to_string() } else { "Pin as favorite (shown at the top)".to_string() }
            aria-label=if is_favorite { format!("Unpin {name_fav} from favorites") } else { format!("Pin {name_fav} as favorite") }
            on:click=move |_| {
                let p = fav_path.clone();
                leptos::task::spawn_local(async move { app::toggle_favorite_flow(m_fav, p).await });
            }>
            <Star size=16 />
        </button>
    };
    // Task 6: compact per-workspace Markdown export (desktop only; browser mode
    // shows a clear error via the flow). Exports every board of this workspace.
    let export_path = w.path.clone();
    let name_exp = name.clone();
    let m_exp = m.clone();
    let export_button = view! {
        <button class="icon-btn" title=format!("Export all boards of {} as Markdown", name_exp) aria-label=format!("Export workspace {name_exp} as Markdown") on:click=move |_| {
            let p = export_path.clone();
            leptos::task::spawn_local(async move { app::export_workspace_markdown_flow(m_exp, p).await });
        }><Download size=16 /></button>
    };
    // Card 312: duplicate into an independent local workspace (same group).
    let copy_path = w.path.clone();
    let name_copy = name.clone();
    let m_copy = m.clone();
    let copy_button = view! {
        <button class="icon-btn" title=format!("Duplicate {} as a new local workspace", name_copy) aria-label=format!("Duplicate workspace {name_copy}") on:click=move |_| {
            let p = copy_path.clone();
            leptos::task::spawn_local(async move {
                app::set_status(m_copy, "Duplicating workspace…");
                match ipc::duplicate_workspace(p).await {
                    Ok(entry) => {
                        app::refresh_workspaces(m_copy).await;
                        app::set_status(m_copy, format!("Created {}", entry.name));
                    }
                    Err(e) => app::set_status(m_copy, format!("could not duplicate workspace: {e}")),
                }
            });
        }><Copy size=16 /></button>
    };
    // Trailing cell: the default workspace is locked, others get a remove button.
    let trailing = if is_default {
        view! { <span class="muted small">default</span> }.into_any()
    } else {
        remove_button(m, name.clone(), remove_path).into_any()
    };
    view! {
        <div class=row_class>
            <span class="ws-card-mark"><Folder size=20 /></span>
            <div class="ws-card-copy">
                <button class="ws-name" title=open_title on:click=move |_| {
                    let p = open_path.clone();
                    leptos::task::spawn_local(async move { app::switch_to_workspace(m, p).await });
                }>{name}</button>
                <span class="ws-path">{path_label}</span>
                {ref_token}
            </div>
            {group_select}
            {star_button}
            {copy_button}
            {export_button}
            {trailing}
        </div>
    }
}

/// The "×" action of a removable workspace row (the file itself is never deleted).
fn remove_button(m: AppModel, name: String, path: String) -> impl IntoView {
    view! {
        <button class="icon-btn" title="Remove from list" on:click=move |_| {
            let name = name.clone();
            let path = path.clone();
            app::request_forget_workspace(m, name, path);
        }><X size=17 /></button>
    }
}

/// One group (folder) block in the known-workspaces list, rendered recursively
/// so subgroups nest inside their parent as an expandable tree. Each head row
/// offers an expand/collapse chevron, "N workspaces" / "M subgroups" badges and
/// rename/delete/new-subgroup/move actions; children (workspace cards + nested
/// groups) sit in a dashed-connector container that is hidden while collapsed.
fn ws_group_tree(
    m: AppModel,
    g: ipc::WorkspaceGroup,
    list: Vec<ipc::WorkspaceEntry>,
    groups: Vec<ipc::WorkspaceGroup>,
) -> impl IntoView {
    let name = g.name.clone(); // consumed by the header text below
    let rename_name = name.clone(); // captured by the rename handler
    let delete_name = name.clone(); // captured by the delete handler
    let id = g.id;
    let parent_id = g.parent_id;
    let alias = g.alias.clone();
    // Stable ref token shown next to the group name (survives renames).
    let ref_token = if alias.is_empty() {
        view! {}.into_any()
    } else {
        let token = format!("#tk:workspacegroup:{alias}");
        view! { <code class="ws-ref-token" title="Stable reference token (survives renames)">{token}</code> }.into_any()
    };
    // Card 180: optional custom mark on the group head. A set icon renders as
    // text/emoji; otherwise the default folder glyph is used. A custom color
    // tints the mark through the --ws-mark-color CSS variable (the SCSS falls
    // back to the theme accent when it is absent).
    let icon = g.icon.clone();
    let color = g.color.clone();
    let mark_style = color
        .as_deref()
        .map(|c| format!("--ws-mark-color:{c}"))
        .unwrap_or_default();
    let group_mark: AnyView = if let Some(text) = icon {
        view! { <span class="ws-group-icon ws-group-icon-custom" style=mark_style>{text}</span> }
            .into_any()
    } else {
        view! { <span class="ws-group-icon" style=mark_style.clone()><Folder size=15 /></span> }
            .into_any()
    };
    // Card 180: per-group "customize" popover for the icon + color above. The
    // drafts start from the current values; Apply sends both fields (empty =
    // clear), which matches the backend's tri-state semantics exactly.
    let style_open = RwSignal::new(false);
    let draft_icon = RwSignal::new(g.icon.clone().unwrap_or_default());
    let draft_color = RwSignal::new(g.color.clone().unwrap_or_default());
    let open_icon = g.icon.clone().unwrap_or_default(); // re-seeds the drafts when the popover opens
    let open_color = g.color.clone().unwrap_or_default();
    // Card 189: favorited workspaces are pinned at the top of each folder.
    let members: Vec<ipc::WorkspaceEntry> = app::favorites_first(
        list.iter()
            .filter(|w| w.group_id == Some(id))
            .cloned()
            .collect(),
    );
    let subgroups: Vec<ipc::WorkspaceGroup> = groups
        .iter()
        .filter(|x| x.parent_id == Some(id))
        .cloned()
        .collect();
    // Count badges shown on the head row ("N workspaces" / "M subgroups").
    let ws_badge = format!(
        "{} {}",
        members.len(),
        if members.len() == 1 {
            "workspace"
        } else {
            "workspaces"
        }
    );
    let sg_count = subgroups.len();
    let sg_badge: AnyView = if sg_count == 0 {
        view! {}.into_any()
    } else {
        let text = format!(
            "{} {}",
            sg_count,
            if sg_count == 1 {
                "subgroup"
            } else {
                "subgroups"
            }
        );
        view! { <span class="ws-badge">{text}</span> }.into_any()
    };
    // Move-to-folder picker: top level plus every folder that is not this
    // folder or one of its subfolders (prevents cycles).
    let move_select: AnyView = view! {
        <select class="ws-group-move-select" title="Move folder to another location (top level or another folder)"
            prop:value=move || parent_id.map(|id| id.to_string()).unwrap_or_default()
            on:change=move |ev| {
                let raw = app::event_target_value(&ev);
                let new_parent = if raw.is_empty() { None } else { raw.parse::<i64>().ok() };
                let m2 = m;
                leptos::task::spawn_local(async move { app::move_group_flow(m2, id, new_parent).await });
            }>
            <option value="">{"(top level)"}</option>
            { groups.iter().filter(|x| !is_ancestor_of(&groups, id, x.id)).map(|x| view! { <option value=x.id.to_string()>{group_path(&groups, x.id)}</option> }).collect::<Vec<_>>() }
        </select>
    }.into_any();

    // Pre-render subgroups into concrete `AnyView`s so the recursive `view!`
    // below does not need to resolve an opaque `impl IntoView` inside the macro.
    let subgroups_views: Vec<AnyView> = subgroups
        .into_iter()
        .map(|s| ws_group_tree(m, s, list.clone(), groups.clone()).into_any())
        .collect();

    // Workspace cards + nested group trees live in one children container so a
    // collapsed group can hide them all with the `.collapsed` class alone.
    let children: AnyView = view! {
        <div class="ws-children">
            <div class="ws-known-grid">{ members.into_iter().map(|w| ws_row(m, w, groups.clone())).collect::<Vec<_>>() }</div>
            { subgroups_views }
        </div>
    }.into_any();

    view! {
        <div class=move || if collapsed_groups().get().contains(&id) { "ws-group collapsed" } else { "ws-group" } data-tk-group-id={id.to_string()} data-tk-group-alias={alias}>
            <div class="row ws-group-head">
                <button class="icon-btn ws-chev" title="Expand/collapse group" on:click=move |_| toggle_group_collapsed(id)><ChevronRight size=16 /></button>
                {group_mark}
                <div class="ws-group-title">
                    <div class="row ws-group-title-row">
                        <span class="ws-group-name">{name}</span>
                        <span class="ws-badge">{ws_badge}</span>
                        {sg_badge}
                    </div>
                    {ref_token}
                </div>
                <span class="spacer"></span>
                {move_select}
                <button class="icon-btn" title="New subfolder" on:click=move |_| {
                    let Some(window) = web_sys::window() else { return; };
                    let Ok(Some(raw)) = window.prompt_with_message_and_default("New subfolder name", "") else { return; };
                    let raw = raw.trim().to_string();
                    if raw.is_empty() { return; };
                    let m2 = m;
                    leptos::task::spawn_local(async move { app::create_group_flow(m2, raw, Some(id)).await });
                }><Folder size=14 /></button>
                <button class="icon-btn" title="Rename group" on:click=move |_| {
                    let Some(window) = web_sys::window() else { return; };
                    let Ok(Some(updated)) = window.prompt_with_message_and_default("Rename group", &rename_name) else { return; };
                    let updated = updated.trim().to_string();
                    if updated.is_empty() || updated == rename_name { return; }
                    let m2 = m;
                    leptos::task::spawn_local(async move { app::rename_group_flow(m2, id, updated).await });
                }><Pencil size=14 /></button>
                <button class="icon-btn" title="Customize icon and color" on:click=move |_| {
                    if !style_open.get() {
                        draft_icon.set(open_icon.clone());
                        draft_color.set(open_color.clone());
                    }
                    style_open.set(!style_open.get());
                }><Palette size=14 /></button>
                <button class="icon-btn danger" title="Delete group (its subfolders are removed; workspaces stay registered)" on:click=move |_| {
                    let m2 = m;
                    app::request_delete_group(m2, id, delete_name.clone());
                }><Trash2 size=14 /></button>
            </div>
            {children}
            // Card 180: customize popover for this group's icon + color. Anchored
            // under the head row; Apply sends both drafts (empty = clear).
            { move || if style_open.get() {
                view! {
                    <div class="ws-style-pop">
                        <div class="row ws-style-row">
                            <span class="ws-style-label">{"Icon"}</span>
                            <input type="text" maxlength=16 placeholder="(default folder)" class="text ws-style-input"
                                prop:value=move || draft_icon.get()
                                on:input=move |ev| draft_icon.set(app::event_target_value(&ev)) />
                        </div>
                        <div class="row ws-style-row">
                            <span class="ws-style-label">{"Color"}</span>
                            <input type="text" maxlength=7 placeholder="#rrggbb (empty = none)" class="text ws-style-input"
                                prop:value=move || draft_color.get()
                                on:input=move |ev| draft_color.set(app::event_target_value(&ev)) />
                        </div>
                        <p class="muted small">{"Empty fields clear the custom mark; the folder icon and theme accent are used as fallback."}</p>
                        <div class="row ws-style-actions">
                            <button class="btn" type="button" on:click=move |_| {
                                let icon = draft_icon.get().trim().to_string();
                                let color = draft_color.get().trim().to_lowercase();
                                if !color.is_empty() && !valid_group_color(&color) {
                                    app::set_status(m, "group color must look like #rrggbb".to_string());
                                    return;
                                }
                                style_open.set(false);
                                let m2 = m;
                                leptos::task::spawn_local(async move { app::set_group_style_flow(m2, id, Some(icon), Some(color)).await });
                            }>{ "Apply" }</button>
                            <button class="icon-btn" title="Close" on:click=move |_| style_open.set(false)><X size=14 /></button>
                        </div>
                    </div>
                }.into_any()
            } else {
                view! {}.into_any()
            }}
        </div>
    }
}

/// Client-side mirror of the backend's group color rule (`#rrggbb`).
fn valid_group_color(s: &str) -> bool {
    let hex = s.strip_prefix('#').unwrap_or("");
    hex.len() == 6
        && hex
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f' | b'A'..=b'F'))
}

/// The "Ungrouped" block: workspaces not assigned to any group.
fn ws_ungrouped_block(
    m: AppModel,
    members: Vec<ipc::WorkspaceEntry>,
    groups: Vec<ipc::WorkspaceGroup>,
) -> impl IntoView {
    // Card 189: favorited workspaces are pinned at the top of this block.
    let members = app::favorites_first(members);
    view! {
        <div class="ws-group" data-tk-group-id="none">
            <div class="row ws-group-head">
                <span class="ws-group-name">"Ungrouped"</span>
                <span class="muted small">{members.len().to_string()}</span>
            </div>
            <div class="ws-known-grid">{ members.into_iter().map(|w| ws_row(m, w, groups.clone())).collect::<Vec<_>>() }</div>
        </div>
    }
}

/// Scrolls the workspace group block into view and flashes it — the landing target for `#tk:workspacegroup:<alias>` clicks. Tries the stable alias attribute first, then a legacy numeric id (cards written before aliases existed). Returns false when the block is not mounted yet (the caller retries).
pub fn center_on_workspace_group(key: &str) -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let Some(doc) = window.document() else {
        return false;
    };
    // Stable alias first; legacy numeric ids from cards written before aliases.
    let el = match doc
        .query_selector(&format!(".ws-group[data-tk-group-alias=\"{key}\"]"))
        .ok()
        .flatten()
    {
        Some(el) => el,
        None if key.parse::<i64>().is_ok() => match doc
            .query_selector(&format!(".ws-group[data-tk-group-id=\"{key}\"]"))
            .ok()
            .flatten()
        {
            Some(el) => el,
            None => return false,
        },
        None => return false,
    };
    let _ = el.scroll_into_view();
    // Drop the class first so a second click on the same ref restarts the animation.
    let _ = el
        .class_list()
        .remove(&js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(
            "tk-flash",
        )));
    if let Some(window) = web_sys::window() {
        let cb = wasm_bindgen::closure::Closure::once_into_js(move || {
            let _ = el
                .class_list()
                .add(&js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(
                    "tk-flash",
                )));
        });
        let _ =
            window.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), 50);
    }
    true
}

/// One row of the folder browser (folder, database file or other file).
fn entry_row(
    m: AppModel,
    browse_path: RwSignal<String>,
    listing: RwSignal<Option<ipc::DirListing>>,
    scan_mode: RwSignal<bool>,
    picked: RwSignal<String>,
    e: ipc::DirEntry,
    selected: bool,
) -> impl IntoView {
    let label = e.name.clone();
    if e.is_dir {
        let dir_path = e.path;
        view! {
            <button class="ws-entry" on:click=move |_| {
                let p = dir_path.clone();
                leptos::task::spawn_local(async move { navigate(m, p, browse_path, listing, scan_mode, picked).await });
            }><Folder size=17 /><span class="ws-entry-label">{label}</span></button>
        }.into_any()
    } else if is_db_file(&e.name) {
        let row_class = if selected {
            "ws-entry selected"
        } else {
            "ws-entry"
        };
        let file_path = e.path;
        view! {
            <button class=row_class on:click=move |_| {
                let v = file_path.clone();
                picked.set(v);
            }>
                <span class="ws-entry-label">{label}</span>
            </button>
        }
        .into_any()
    } else {
        view! {
            <div class="ws-entry other"><span class="ws-entry-label">{label}</span></div>
        }
        .into_any()
    }
}

/// One row of recursive-scan results; "Add" registers the database on the spot.
fn scan_row(m: AppModel, p: String) -> impl IntoView {
    let title = p.clone();
    let name_label = base_name(&p);
    view! {
        <div class="ws-entry" title=title>
            <span class="ws-entry-label">{name_label}</span>
            <button class="btn" type="button" on:click=move |_| {
                let p2 = p.clone();
                leptos::task::spawn_local(async move { app::add_existing_workspace(m, p2).await });
            }>{ "Add" }</button>
        </div>
    }
    .into_any()
}

/// The confirmation bar shown after picking a database file in the browser.
fn picked_bar(m: AppModel, path: String) -> impl IntoView {
    view! {
        <div class="row ws-picked">
            <span class="muted small">Selected:</span>
            <span class="ws-path">{path.clone()}</span>
            <button class="btn primary" type="button" on:click=move |_| {
                let p2 = path.clone();
                leptos::task::spawn_local(async move { app::add_existing_workspace(m, p2).await });
            }>{ "Add workspace" }</button>
        </div>
    }
}

/// The "Workspaces" main area: known workspaces with the active marker, a
/// create-new flow and an add-existing folder browser (plain listing plus an
/// optional recursive scan).
pub fn WorkspaceArea(m: AppModel) -> impl IntoView {
    // Local UI state for the "add existing" browser.
    let new_name = RwSignal::new(String::new());
    let pg_url = RwSignal::new(String::new());
    let pg_password = RwSignal::new(String::new());
    let pg_name = RwSignal::new(String::new());
    // The password is only held until it is handed to the vault.
    let pg_submit = move |copy_from: Option<String>| {
        let url = pg_url.get_untracked().trim().to_string();
        if url.is_empty() { app::set_status(m, "enter a PostgreSQL URL first"); return; }
        let password = pg_password.get_untracked();
        pg_password.set(String::new());
        let name = pg_name.get_untracked();
        leptos::task::spawn_local(async move { app::connect_postgres_workspace(m, url, password, name, copy_from).await });
    };
    // Name typed into the "add group" input of the known-workspaces section.
    let new_group_name = RwSignal::new(String::new());
    // Folder currently shown in the browser ("" = current working directory).
    let browse_path = RwSignal::new(String::new());
    let listing: RwSignal<Option<ipc::DirListing>> = RwSignal::new(None);
    // True while recursive-scan results replace the folder listing.
    let scan_mode = RwSignal::new(false);
    let scan_results: RwSignal<Vec<String>> = RwSignal::new(Vec::new());
    // Database file picked in the browser ("" = nothing selected).
    let picked = RwSignal::new(String::new());
    /// Optional default author recorded in `taskitty.json` (member id; None = no author).
    let link_author_id: RwSignal<Option<i64>> = RwSignal::new(None);
    // Target group for "create from subfolders" (None = ungrouped).
    let batch_group_id: RwSignal<Option<i64>> = RwSignal::new(None);
    // Structured outcomes of the last batch create (None = nothing to show yet).
    let batch_results: RwSignal<Option<Vec<ipc::BatchOutcome>>> = RwSignal::new(None);
    // Workspace-owned release metadata is separate from application settings.
    let version_open = RwSignal::new(false);
    let workspace_version = RwSignal::new(String::new());
    // Free-form description of the active workspace (task 283), saved in the
    // database file itself rather than the machine-local registry.
    let workspace_description = RwSignal::new(String::new());

    // Entering the manager refreshes both lists; the browser starts at cwd.
    leptos::task::spawn_local(async move {
        app::refresh_workspaces(m).await;
        // `try_set`: the view can be gone before these answers arrive.
        if let Ok(version) = ipc::workspace_version().await { workspace_version.try_set(version); }
        if let Ok(description) = ipc::workspace_description().await { workspace_description.try_set(description); }
        load_folder(m, browse_path, listing, picked).await;
    });

    view! {
        <div class="ws-view">
            <header class="ws-head view-header vh-roomy">
                <div><span class="eyebrow">Data</span><h2>Workspaces</h2><p>A workspace is one Taskitty database file. Switching it changes every board, milestone and member you see.</p></div>
                <button class="btn tb-btn" type="button" title="Open settings for the active workspace" aria-label="Workspace settings" on:click=move |_| {
                    let version = workspace_version;
                    leptos::task::spawn_local(async move {
                        match ipc::workspace_version().await {
                            Ok(value) => { version.set(value); version_open.set(true); }
                            Err(error) => app::set_status(m, format!("could not load workspace settings: {error}")),
                        }
                    });
                }><Pencil size=15 /><span class="tb-label">"Workspace settings"</span></button>
            </header>

            {move || if version_open.get() {
                view! {
                    <div class="entity-overlay" on:click=move |_| version_open.set(false)>
                        <section class="entity-overlay-content" role="dialog" aria-label="Workspace settings" on:click=move |ev| ev.stop_propagation()>
                            <header><div><span class="eyebrow">"Workspace settings"</span><h3>{move || m.active_workspace_name.get()}</h3></div><button class="modal-close" title="Close" on:click=move |_| version_open.set(false)><X size=18 /></button></header>
                            <p class="muted small">"Version and description are saved in this workspace database and travel with it."</p>
                            <div class="settings-context-row"><span class="settings-context-icon"><Star size=20 /></span><div><strong>{move || workspace_version.get()}</strong><small>"Current release version"</small></div></div>
                            <label class="field"><span>{"Description"}</span><textarea class="ws-settings-description" rows=4 placeholder="What is this workspace for?" prop:value=move || workspace_description.get() on:input=move |ev| workspace_description.set(crate::app::event_target_value(&ev))></textarea></label>
                            <div class="row overlay-actions">
                                {[("major", "Major"), ("feature", "Feature"), ("patch", "Patch")].into_iter().map(|(kind, label)| {
                                    let kind = kind.to_string();
                                    view! { <button class="btn" type="button" on:click=move |_| {
                                        let kind = kind.clone();
                                        leptos::task::spawn_local(async move {
                                            match ipc::bump_workspace_version(kind).await {
                                                Ok(value) => { workspace_version.set(value.clone()); app::set_status(m, format!("workspace version bumped to {value}")); }
                                                Err(error) => app::set_status(m, format!("could not bump workspace version: {error}")),
                                            }
                                        });
                                    }>{label}</button> }
                                }).collect::<Vec<_>>()}
                                <button class="btn" type="button" title="Save the description in this workspace database" on:click=move |_| {
                                    let text = workspace_description.get().trim().to_string();
                                    leptos::task::spawn_local(async move {
                                        match ipc::save_workspace_description(text.clone()).await {
                                            Ok(()) => { workspace_description.set(text); app::set_status(m, "workspace description saved"); },
                                            Err(error) => app::set_status(m, format!("could not save workspace description: {error}")),
                                        }
                                    });
                                }>{"Save description"}</button>
                            </div>
                        </section>
                    </div>
                }.into_any()
            } else { view! {}.into_any()}}

            <section class="ws-overview" hidden=move || m.ws_page.get() != app::WorkspacePage::Browse>
                <article><span>"Registered"</span><strong>{move || m.workspaces.get().len()}</strong><small>"workspace databases"</small></article>
                <article><span>"Groups"</span><strong>{move || m.workspace_groups.get().len()}</strong><small>"workspace groups"</small></article>
                <article class="active"><span>"Current workspace"</span><strong>{move || m.active_workspace_name.get()}</strong><small>"Boards and reports read from here"</small></article>
                <article><span>"Storage"</span><strong>"Local"</strong><small>"Unity-compatible SQLite files"</small></article>
            </section>

            // --- known workspaces -------------------------------------------------
            <section class="ws-section ws-known-section" hidden=move || m.ws_page.get() != app::WorkspacePage::Browse>
                <h4 class="ws-section-title"><span>Known workspaces</span><span>{move || m.workspaces.get().len()}</span></h4>
                { move || {
                    let list = m.workspaces.get();
                    if list.is_empty() {
                        view! { <p class="muted small">{ "Loading…" }</p> }.into_any()
                    } else {
                        let groups = m.workspace_groups.get();
                        let mut blocks = Vec::new();
                        for g in &groups {
                            if g.parent_id.is_none() {
                                blocks.push(ws_group_tree(m, g.clone(), list.clone(), groups.clone()).into_any());
                            }
                        }
                        let ungrouped: Vec<ipc::WorkspaceEntry> = list.iter().filter(|w| w.group_id.is_none()).cloned().collect();
                        if !ungrouped.is_empty() {
                            blocks.push(ws_ungrouped_block(m, ungrouped, groups.clone()).into_any());
                        }
                        blocks.into_any()
                    }
                }}
                <div class="row ws-new-row">
                    <input class="text" placeholder="New group name…"
                        prop:value=move || new_group_name.get()
                        on:input=move |ev| new_group_name.set(app::event_target_value(&ev))
                        on:keydown=move |ev| {
                            if ev.key() == "Enter" {
                                let m2 = m;
                                leptos::task::spawn_local(async move { submit_new_group(m2, new_group_name).await });
                            }
                        }
                    />
                    <button class="btn" type="button" on:click=move |_| { let m2 = m; leptos::task::spawn_local(async move { submit_new_group(m2, new_group_name).await }); }>{ "Add group" }</button>
                </div>
            </section>

            // --- create new ---------------------------------------------------------
            <section class="ws-section" hidden=move || m.ws_page.get() != app::WorkspacePage::Create>
                <h4 class="ws-section-title"><span>New workspace</span></h4>
                <div class="row ws-new-row">
                    <input class="text" placeholder="Workspace name…"
                        prop:value=move || new_name.get()
                        on:input=move |ev| new_name.set(app::event_target_value(&ev))
                        on:keydown=move |ev| {
                            if ev.key() == "Enter" {
                                let n = new_name.get().trim().to_string();
                                if !n.is_empty() {
                                    new_name.set(String::new());
                                    leptos::task::spawn_local(async move { app::create_and_open_workspace(m, n).await });
                                }
                            }
                        }
                    />
                    <button class="btn primary" type="button" on:click=move |_| leptos::task::spawn_local(async move { submit_new(m, new_name).await })>{ "Create" }</button>
                </div>
            </section>

            {move || if ipc::is_tauri() {
                view! {
                    <section class="ws-section" hidden=move || m.ws_page.get() != app::WorkspacePage::Create>
                        <h4 class="ws-section-title"><span>PostgreSQL workspace</span></h4>
                        <p class="muted small">{"Keep a workspace on a PostgreSQL server instead of a local file. Use an empty database. The password is saved in your system's credential vault, not in Taskitty's files. Shared online workspaces and file-based attachments stay on local workspaces."}</p>
                        <div class="ws-pg-grid">
                            <label class="field"><span>"Connection URL"</span><input class="text" placeholder="postgres://user@host:5432/taskitty?sslmode=require" autocomplete="off" spellcheck="false" prop:value=move || pg_url.get() on:input=move |ev| pg_url.set(app::event_target_value(&ev)) /></label>
                            <label class="field"><span>"Password"</span><input class="text" type="password" autocomplete="off" prop:value=move || pg_password.get() on:input=move |ev| pg_password.set(app::event_target_value(&ev)) /></label>
                            <label class="field"><span>"Name (optional)"</span><input class="text" placeholder="Team board" prop:value=move || pg_name.get() on:input=move |ev| pg_name.set(app::event_target_value(&ev)) /></label>
                        </div>
                        <div class="row ws-pg-actions">
                            <button class="btn primary" type="button" title="Connect to the database, creating the workspace tables if it is empty" on:click=move |_| pg_submit(None)><Database size=15 />{ "Connect" }</button>
                            <button class="btn" type="button" title="Copy the open workspace into this empty database. The local workspace is not changed." on:click=move |_| {
                                let active = m.workspaces.get_untracked().into_iter().find(|w| w.active).map(|w| w.path);
                                match active {
                                    Some(path) => pg_submit(Some(path)),
                                    None => app::set_status(m, "open a workspace to copy first"),
                                }
                            }><Copy size=15 />{ "Copy open workspace here" }</button>
                        </div>
                    </section>
                    <section class="ws-section" hidden=move || m.ws_page.get() != app::WorkspacePage::Folder>
                        <h4 class="ws-section-title"><span>Link this project</span></h4>
                        <p class="muted small">{"Create taskitty.json in the folder currently shown below. It links that project to the active workspace and optionally records a default author."}</p>
                            <label class="field" title="Recorded as authorId/authorName; scripts attribute tasks and comments they create to this member">
                                <span>{"Default author"}</span>
                                <select prop:value=move || link_author_id.get().map(|id| id.to_string()).unwrap_or_default() on:change=move |ev| { let raw = app::event_target_value(&ev); link_author_id.set(if raw.is_empty() { None } else { raw.parse::<i64>().ok() }); }>
                                    <option value="">{"(no default author)"}</option>
                                    { move || m.members.get().iter().map(|member| view! { <option value=member.id.to_string()>{member.name.clone()}</option> }).collect::<Vec<_>>() }
                                </select>
                            </label>
                        <button class="btn" type="button" on:click=move |_| {
                            let dir = listing.get_untracked().map(|folder| folder.current).unwrap_or_else(|| browse_path.get_untracked());
                            if dir.is_empty() { app::set_status(m, "wait for the folder browser to load"); return; }
                                let author = link_author_id.get().and_then(|aid| m.members.get().into_iter().find(|member| member.id == aid)).map(|member| (member.id, member.name.clone()));
                            leptos::task::spawn_local(async move { write_project_config_flow(m, dir, author).await });
                        }>{ "Create taskitty.json here" }</button>
                    </section>
                }.into_any()
            } else { view! {}.into_any() }}

            // --- add existing --------------------------------------------------------
            <section class="ws-section" hidden=move || m.ws_page.get() != app::WorkspacePage::Folder>
                <h4 class="ws-section-title"><span>Add an existing database</span></h4>
                <div class="row ws-pathbar">
                    <button class="btn" type="button" title="Up one folder" on:click=move |_| leptos::task::spawn_local(async move { go_up(m, browse_path, listing, scan_mode, picked).await })>{ "↑" }</button>
                    <span class="ws-path current">{move || if browse_path.get().is_empty() { "(current directory)".to_string() } else { browse_path.get() }}</span>
                    <span class="spacer"></span>
                    <button class="btn" type="button" title="Reload this folder" on:click=move |_| leptos::task::spawn_local(async move { reload_current(m, browse_path, listing, scan_mode, picked).await })>{ "Refresh" }</button>
                    <button class="btn" type="button" title="Recursively search this folder for databases" on:click=move |_| leptos::task::spawn_local(async move { run_scan(m, browse_path.get(), scan_mode, scan_results).await })>{ "Scan…" }</button>
                </div>

                // Batch create: one workspace per immediate subfolder of this folder.
                { move || if scan_mode.get() { view! {}.into_any() } else {
                    let count = listing.get().map(|l| l.entries.iter().filter(|e| e.is_dir).count()).unwrap_or(0);
                    view! {
                        <div class="row ws-batch-bar">
                            <span class="muted small">{"Batch:"}</span>
                            <select class="ws-group-select" title="Target group for the new workspaces (or leave ungrouped)"
                                prop:value=move || batch_group_id.get().map(|id| id.to_string()).unwrap_or_default()
                                on:change=move |ev| {
                                    let raw = app::event_target_value(&ev);
                                    batch_group_id.set(if raw.is_empty() { None } else { raw.parse::<i64>().ok() });
                                }>
                                <option value="">{"(no group)"}</option>
                                { move || m.workspace_groups.get().iter().map(|g| view! { <option value=g.id.to_string()>{group_path(&m.workspace_groups.get(), g.id)}</option> }).collect::<Vec<_>>() }
                            </select>
                            <button class="btn" type="button" disabled=count == 0
                                title="Create one workspace per immediate subfolder of this folder (existing workspaces are skipped)"
                                on:click=move |_| {
                                    let dir = listing.get_untracked().map(|folder| folder.current).unwrap_or_else(|| browse_path.get_untracked());
                                    if dir.is_empty() { app::set_status(m, "wait for the folder browser to load"); return; }
                                    let subdirs = listing.get_untracked().map(|l| l.entries.iter().filter(|e| e.is_dir).count()).unwrap_or(0);
                                    if subdirs == 0 { return; }
                                    let groups = m.workspace_groups.get_untracked();
                                    let group_label = batch_group_id.get_untracked()
                                        .and_then(|gid| groups.iter().find(|g| g.id == gid))
                                        .map(|g| format!(" into the “{}” group", group_path(&groups, g.id)))
                                        .unwrap_or_default();
                                    let Some(window) = web_sys::window() else { return; };
                                    let confirmed = window.confirm_with_message(&format!(
                                        "Create {subdirs} workspace(s), one per immediate subfolder of\n{dir}{group_label}?\nWorkspaces that already exist are skipped."
                                    )).unwrap_or(false);
                                    if !confirmed { return; }
                                    let gid = batch_group_id.get_untracked();
                                    leptos::task::spawn_local(async move { run_batch_create(m, dir, gid, batch_results).await });
                                }>
                                {"Create from subfolders…"}
                            </button>
                        </div>
                    }.into_any()
                }}

                // Structured outcomes of the last batch create (created / skipped / failed).
                { move || {
                    let Some(outcomes) = batch_results.get() else { return view! {}.into_any() };
                    let created = outcomes.iter().filter(|o| o.status == "created").count();
                    let skipped = outcomes.iter().filter(|o| o.status == "skipped").count();
                    let failed = outcomes.iter().filter(|o| o.status == "failed").count();
                    let rows: Vec<AnyView> = outcomes.iter().map(|o| {
                        let tag_class = match o.status.as_str() {
                            "created" => "ws-batch-tag created",
                            "skipped" => "ws-batch-tag skipped",
                            _ => "ws-batch-tag failed",
                        };
                        view! {
                            <div class="row ws-batch-row">
                                <span class=tag_class>{o.status.to_uppercase()}</span>
                                <span class="ws-entry-label">{o.name.clone()}</span>
                                { o.detail.as_ref().map(|d| view! { <span class="muted small ws-batch-detail">{d.clone()}</span> }.into_any()).unwrap_or_else(|| view! {}.into_any()) }
                            </div>
                        }.into_any()
                    }).collect();
                    view! {
                        <div class="ws-batch-results">
                            <div class="row">
                                <span class="muted small">{format!("{created} created · {skipped} skipped · {failed} failed")}</span>
                                <span class="spacer"></span>
                                <button class="icon-btn" title="Dismiss results" on:click=move |_| batch_results.set(None)><X size=14 /></button>
                            </div>
                            {rows}
                        </div>
                    }.into_any()
                }}

                <div class="ws-browse-list">
                    { move || {
                        let mut items: Vec<AnyView> = vec![];
                        if scan_mode.get() {
                            let results = scan_results.get();
                            for p in results.iter().cloned() {
                                items.push(scan_row(m, p).into_any());
                            }
                            if results.is_empty() {
                                items.push(view! { <p class="muted small">No Taskitty databases found under this folder.</p> }.into_any());
                            }
                        } else if let Some(l) = listing.get() {
                            for e in l.entries.iter() {
                                let selected = picked.get() == e.path;
                                items.push(entry_row(m, browse_path, listing, scan_mode, picked, e.clone(), selected).into_any());
                            }
                        } else {
                            items.push(view! { <p class="muted small">{ "Loading…" }</p> }.into_any());
                        }
                        items
                    }}

                    { move || {
                        let mut items: Vec<AnyView> = vec![];
                        if !picked.get().is_empty() {
                            items.push(picked_bar(m, picked.get()).into_any());
                        }
                        items
                    }}
                </div>
            </section>
        </div>
    }
}
