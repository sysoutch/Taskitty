//! Workspaces manager: switch between Taskitty database files, create new ones
//! and register existing `.sqlite` / `.taskitty` databases through an in-app
//! folder browser (`list_dir` — the backend exposes no native dialogs).

use std::collections::HashSet;
use std::sync::OnceLock;

use leptos::prelude::*;
use lucide_leptos::{ChevronRight, Folder, Pencil, Trash2, X};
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
    let dir = browse_path.get_untracked();
    match ipc::list_dir(dir.clone()).await {
        Ok(l) if browse_path.get_untracked() == dir => {
            picked.set(String::new());
            listing.set(Some(l));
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
/// folder comes from the same user-navigated browser used for database import, and `board` becomes the recorded default board.
async fn write_project_config_flow(m: AppModel, dir: String, board: Option<(i64, String)>, author: Option<(i64, String)>) {
    let Some(workspace) = m.workspaces.get_untracked().into_iter().find(|entry| entry.active) else {
        app::set_status(m, "choose a workspace before creating project config");
        return;
    };
    let target = format!("{}{}taskitty.json", dir.trim_end_matches(['/', '\\']), std::path::MAIN_SEPARATOR);
    let board_note = match &board { Some((_, name)) => format!(" (default board “{name}”)"), None => String::new() };
    let author_note = match &author { Some((_, name)) => format!(" and record “{name}” as the default author"), None => String::new() };

    let confirmed = web_sys::window()
        .and_then(|window| window.confirm_with_message(&format!("Create or replace {target}? It will point this project at workspace “{}”{board_note}{author_note}.", workspace.name)).ok())
        .unwrap_or(false);
    if !confirmed { return; }
    let (board_id, board_name) = match &board { Some((id, name)) => (Some(*id), Some(name.clone())), None => (None, None) };
    let (author_id, author_name) = match &author { Some((id, name)) => (Some(*id), Some(name.clone())), None => (None, None) };
    match ipc::write_project_config(dir, workspace.path, true, board_id, board_name, author_id, author_name).await {
        Ok(path) => app::set_status(m, format!("project config saved: {path}")),
        Err(error) => app::set_status(m, format!("cannot save project config: {error}")),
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
fn group_path(groups: &[ipc::WorkspaceGroup], id: i64) -> String {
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
        let token = format!("#tk:workspace-{alias}");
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
fn ws_group_tree(m: AppModel, g: ipc::WorkspaceGroup, list: Vec<ipc::WorkspaceEntry>, groups: Vec<ipc::WorkspaceGroup>) -> impl IntoView {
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
        let token = format!("#tk:workspacegroup-{alias}");
        view! { <code class="ws-ref-token" title="Stable reference token (survives renames)">{token}</code> }.into_any()
    };
    let members: Vec<ipc::WorkspaceEntry> = list.iter().filter(|w| w.group_id == Some(id)).cloned().collect();
    let subgroups: Vec<ipc::WorkspaceGroup> = groups.iter().filter(|x| x.parent_id == Some(id)).cloned().collect();
    // Count badges shown on the head row ("N workspaces" / "M subgroups").
    let ws_badge = format!("{} {}", members.len(), if members.len() == 1 { "workspace" } else { "workspaces" });
    let sg_count = subgroups.len();
    let sg_badge: AnyView = if sg_count == 0 {
        view! {}.into_any()
    } else {
        let text = format!("{} {}", sg_count, if sg_count == 1 { "subgroup" } else { "subgroups" });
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
                <span class="ws-group-icon"><Folder size=15 /></span>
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
                <button class="icon-btn danger" title="Delete group (its subfolders are removed; workspaces stay registered)" on:click=move |_| {
                    let m2 = m;
                    app::request_delete_group(m2, id, delete_name.clone());
                }><Trash2 size=14 /></button>
            </div>
            {children}
        </div>
    }
}

/// The "Ungrouped" block: workspaces not assigned to any group.
fn ws_ungrouped_block(m: AppModel, members: Vec<ipc::WorkspaceEntry>, groups: Vec<ipc::WorkspaceGroup>) -> impl IntoView {
    view! {
        <div class="ws-group">
            <div class="row ws-group-head">
                <span class="ws-group-name">"Ungrouped"</span>
                <span class="muted small">{members.len().to_string()}</span>
            </div>
            <div class="ws-known-grid">{ members.into_iter().map(|w| ws_row(m, w, groups.clone())).collect::<Vec<_>>() }</div>
        </div>
    }
}

/// Scrolls the workspace group block into view and flashes it — the landing target for `#tk:workspacegroup-<alias>` clicks. Tries the stable alias attribute first, then a legacy numeric id (cards written before aliases existed). Returns false when the block is not mounted yet (the caller retries).
pub fn center_on_workspace_group(key: &str) -> bool {
    let Some(window) = web_sys::window() else { return false };
    let Some(doc) = window.document() else { return false };
    // Stable alias first; legacy numeric ids from cards written before aliases.
    let el = match doc.query_selector(&format!(".ws-group[data-tk-group-alias=\"{key}\"]")).ok().flatten() {
        Some(el) => el,
        None if key.parse::<i64>().is_ok() => match doc.query_selector(&format!(".ws-group[data-tk-group-id=\"{key}\"]")).ok().flatten() {
            Some(el) => el,
            None => return false,
        },
        None => return false,
    };
    let _ = el.scroll_into_view();
    // Drop the class first so a second click on the same ref restarts the animation.
    let _ = el.class_list().remove(&js_sys::Array::of1(&wasm_bindgen::JsValue::from_str("tk-flash")));
    if let Some(window) = web_sys::window() {
        let cb = wasm_bindgen::closure::Closure::once_into_js(move || {
            let _ = el.class_list().add(&js_sys::Array::of1(&wasm_bindgen::JsValue::from_str("tk-flash")));
        });
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), 50);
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
        let row_class = if selected { "ws-entry selected" } else { "ws-entry" };
        let file_path = e.path;
        view! {
            <button class=row_class on:click=move |_| {
                let v = file_path.clone();
                picked.set(v);
            }>
                <span class="ws-entry-label">{label}</span>
            </button>
        }.into_any()
    } else {
        view! {
            <div class="ws-entry other"><span class="ws-entry-label">{label}</span></div>
        }.into_any()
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
    }.into_any()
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
    // Board recorded as boardId when generating taskitty.json (None = first available).
    let link_board_id: RwSignal<Option<i64>> = RwSignal::new(None);
    /// Optional default author recorded in `taskitty.json` (member id; None = no author).
    let link_author_id: RwSignal<Option<i64>> = RwSignal::new(None);

    // Entering the manager refreshes both lists; the browser starts at cwd.
    leptos::task::spawn_local(async move {
        app::refresh_workspaces(m).await;
        load_folder(m, browse_path, listing, picked).await;
    });

    view! {
        <div class="ws-view">
            <header class="ws-head">
                <div><span class="eyebrow">Data</span><h3>Workspaces</h3></div>
                <p>A workspace is one Taskitty database file. Switching it changes every board, milestone and member you see.</p>
            </header>

            <section class="ws-overview">
                <article><span>"REGISTERED"</span><strong>{move || m.workspaces.get().len()}</strong><small>"workspace databases"</small></article>
                <article><span>"GROUPS"</span><strong>{move || m.workspace_groups.get().len()}</strong><small>"workspace groups"</small></article>
                <article class="active"><span>"CURRENT WORKSPACE"</span><strong>{move || m.active_workspace_name.get()}</strong><small>"Boards and reports read from here"</small></article>
                <article><span>"STORAGE"</span><strong>"Local"</strong><small>"Unity-compatible SQLite files"</small></article>
            </section>

            // --- known workspaces -------------------------------------------------
            <section class="ws-section ws-known-section">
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
            <section class="ws-section">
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
                let board_options = move || {
                    let boards = m.boards.get();
                    let entries = if boards.is_empty() {
                        vec![(0i64, String::from("No boards in this workspace yet"))]
                    } else {
                        boards.iter().map(|b| (b.id, b.name.clone())).collect::<Vec<_>>()
                    };
                    entries.into_iter().map(|(id, name)| view! { <option value=id.to_string()>{name}</option> }).collect::<Vec<_>>()
                };



                view! {
                    <section class="ws-section">
                        <h4 class="ws-section-title"><span>Link this project</span></h4>
                        <p class="muted small">{"Create taskitty.json in the folder currently shown below. It links that project to the active workspace, records the selected board as its default for Taskitty scripts, and optionally a default author."}</p>
                            <label class="field" title="Recorded as boardId/boardName; scripts use it as this project's documentation board">
                                <span>{"Default board"}</span>
                                <select prop:value=move || { let boards = m.boards.get(); link_board_id.get().unwrap_or_else(|| boards.first().map(|b| b.id).unwrap_or(0)).to_string() } on:change=move |ev| { let raw = app::event_target_value(&ev); link_board_id.set(raw.parse::<i64>().ok()); }>{board_options}</select>
                            </label>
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
                                let chosen = link_board_id.get();
                                let boards = m.boards.get();
                                let board = chosen.or_else(|| boards.first().map(|b| b.id)).and_then(|id| boards.iter().find(|b| b.id == id).map(|b| (b.id, b.name.clone())));
                                let author = link_author_id.get().and_then(|aid| m.members.get().into_iter().find(|member| member.id == aid)).map(|member| (member.id, member.name.clone()));
                            leptos::task::spawn_local(async move { write_project_config_flow(m, dir, board, author).await });
                        }>{ "Create taskitty.json here" }</button>
                    </section>
                }.into_any()
            } else { view! {}.into_any() }}

            // --- add existing --------------------------------------------------------
            <section class="ws-section">
                <h4 class="ws-section-title"><span>Add an existing database</span></h4>
                <div class="row ws-pathbar">
                    <button class="btn" type="button" title="Up one folder" on:click=move |_| leptos::task::spawn_local(async move { go_up(m, browse_path, listing, scan_mode, picked).await })>{ "↑" }</button>
                    <span class="ws-path current">{move || if browse_path.get().is_empty() { "(current directory)".to_string() } else { browse_path.get() }}</span>
                    <span class="spacer"></span>
                    <button class="btn" type="button" title="Reload this folder" on:click=move |_| leptos::task::spawn_local(async move { reload_current(m, browse_path, listing, scan_mode, picked).await })>{ "Refresh" }</button>
                    <button class="btn" type="button" title="Recursively search this folder for databases" on:click=move |_| leptos::task::spawn_local(async move { run_scan(m, browse_path.get(), scan_mode, scan_results).await })>{ "Scan…" }</button>
                </div>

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

