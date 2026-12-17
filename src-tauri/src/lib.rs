//! Taskitty for Tauri: a Rust re-implementation of the Unity kanban app that
//! reads and writes the exact same SQLite files (`taskitty.sqlite` /
//! `*.taskitty`). The DDL is preserved verbatim in [`schema`]; all IPC
//! commands operate on the real database, so boards created here open in the
//! original app (and vice versa).

pub mod agent_context;
pub mod api;
pub mod automation_worker;
pub mod board_preset;
pub mod task_scripts;
pub mod attachment_store;
pub mod blog_credentials;
pub mod db;
pub mod pg_workspace;
pub mod sql;
pub mod exports;
pub mod graph;
pub mod mutate;
pub mod milestone_sync;
pub mod links;
pub mod llm;
pub mod online_workspace;
pub mod query;
pub mod schema;
pub mod voice;
pub mod workspace;
pub mod xworkspace;

use crate::sql::Connection;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder};
use taskitty_model::{Attachment, Board, CalendarTask, CardFilter, ExportFormat, ExportScope, FlowChart, List, MediaItem, MentionEntry, Member, MindMapThought, Milestone, MilestoneCategory, Note, OutlookTask, ReportTask, Tag, Task, TemplateCategory};

use crate::db::AppDb;

/// Shared application state: one SQLite database per app instance. The handle
/// sits behind a mutex because `switch_workspace` replaces it at runtime.
pub struct AppState {
    db: std::sync::Mutex<AppDb>,
    /// A one-shot deep-link target supplied by Windows' `taskitty://` protocol.
    launch_task_id: std::sync::Mutex<Option<i64>>,
}
#[derive(serde::Serialize)]
struct AttachmentMigrationResult {
    migrated: usize,
    backup_path: String,
}

/// A database supplied by Windows Explorer's "Open in Taskitty" command.
/// Only recognised workspace files are considered, and they must pass the
/// normal schema validation before becoming the active workspace.
fn launch_workspace() -> Option<std::path::PathBuf> {
    let path = std::env::args_os().nth(1).map(std::path::PathBuf::from)?;
    let name = path.file_name()?.to_string_lossy();
    if !path.is_file() || !workspace::is_workspace_file(&name) {
        eprintln!("[taskitty] ignoring unsupported launch argument: {}", path.display());
        return None;
    }
    match workspace::validate_taskitty_db(&path) {
        Ok(()) => Some(path),
        Err(error) => {
            eprintln!("[taskitty] cannot open requested workspace {}: {error}", path.display());
            None
        }
    }
}

impl Default for AppState {
    fn default() -> Self {
        let dir = workspace::data_dir();
        std::fs::create_dir_all(&dir).expect("failed to create taskitty data dir");
        // A launched desktop executable is the most reliable discovery source
        // for the optional Explorer context-menu installer. Persisting it is
        // necessary because a child app cannot set its caller's environment.
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::fs::write(dir.join("taskitty-exe-path"), format!("{}\n", exe.display()));
        }
        // Seed the registry so template databases (Documentation.sqlite
        // in the project root when running from a dev checkout) show up on first
        // launch; the active selection survives restarts via workspaces.json.
        let reg_file = workspace::registry_file();
        let mut reg = workspace::Registry::load(&reg_file);
        let mut scan_dirs = vec![dir.clone()];
        if let Some(cwd) = std::env::current_dir().ok() {
            scan_dirs.push(cwd);
        }
        workspace::seed(&mut reg, &scan_dirs);

        // Open the previously active workspace when it still exists; otherwise
        // fall back to the default (a corrupt stored file must not brick startup).
        let default_path = workspace::default_db_path();
        let active_path = launch_workspace().unwrap_or_else(|| reg
            .active
            .as_deref()
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_file() || sql::is_postgres_url(&p.to_string_lossy()))
            .unwrap_or_else(|| default_path.clone()));
        if !reg.workspaces.iter().any(|p| workspace::same_path_str(p, &active_path.to_string_lossy())) {
            reg.workspaces.push(active_path.to_string_lossy().into_owned());
        }
        reg.active = Some(active_path.to_string_lossy().into_owned());
        let _ = reg.save(&reg_file); // best effort: a read-only profile must not block startup

        // `open` runs the DDL on first use, so an empty file becomes a valid
        // Taskitty database. A corrupt active file falls back to the default.
        let db = match AppDb::open(&active_path) {
            Ok(db) => db,
            Err(e) => {
                if workspace::same_path_str(&active_path.to_string_lossy(), &default_path.to_string_lossy()) {
                    panic!("failed to open taskitty database: {e}");
                }
                eprintln!(
                    "[taskitty] cannot open {} ({e}); falling back to {}",
                    active_path.display(),
                    default_path.display()
                );
                AppDb::open(&default_path).expect("failed to open taskitty database")
            }
        };
        Self {
            db: std::sync::Mutex::new(db),
            launch_task_id: std::sync::Mutex::new(launch_task_id()),
        }
    }
}

/// Runs `f` with the single database connection (serializing all access).
fn with_db<R>(state: &State<'_, AppState>, f: impl FnOnce(&mut Connection) -> Result<R, rusqlite::Error>) -> Result<R, String> {
    state.db.lock().unwrap_or_else(|e| e.into_inner()).with_conn(f).map_err(|e| e.to_string())
}

/// Like [`with_db`] for closures that already report errors as text.
fn with_db_str<R>(state: &State<'_, AppState>, f: impl FnOnce(&mut Connection) -> Result<R, String>) -> Result<R, String> {
    state.db.lock().unwrap_or_else(|e| e.into_inner()).with_conn(f)
}

// ---------------------------------------------------------------------------
// Boards & lists (Unity: UR_TkWorkspace.AddBoard / RemoveBoard / ...)
// ---------------------------------------------------------------------------

#[tauri::command]
fn list_boards(state: State<'_, AppState>) -> Result<Vec<Board>, String> {
    with_db(&state, |conn| query::list_boards(conn)).map_err(|e| e.to_string())
}

/// A cheap workspace-wide change marker for the desktop's idle-board refresh.
#[tauri::command]
fn workspace_activity_stamp(state: State<'_, AppState>) -> Result<String, String> {
    with_db(&state, |conn| {
        conn.query_row(
            "SELECT COALESCE(MAX(last_activity_datetime), '') FROM card WHERE deleted = 0",
            [],
            |row| row.get(0),
        )
    })
    .map_err(|e| e.to_string())
}

/// Consumes the task id passed at desktop launch through `taskitty://task/<id>`.
#[tauri::command]
fn take_launch_task_id(state: State<'_, AppState>) -> Option<i64> {
    state.launch_task_id.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[tauri::command]
fn open_board(board_id: i64, state: State<'_, AppState>) -> Result<Board, String> {
    eprintln!("[debug ipc] open_board board_id={board_id}");
    let res = with_db(&state, |conn| query::load_board(conn, board_id))
        .map_err(|e| e);
    if let Ok(b) = &res {
        for l in &b.lists {
            eprintln!(
                "[debug ipc]   list id={} '{}' -> {} tasks: {:?}",
                l.id,
                l.name,
                l.tasks.len(),
                l.tasks.iter().map(|t| t.id).collect::<Vec<_>>()
            );
        }
    } else {
        eprintln!("[debug ipc]   ERR: {:?}", res);
    }
    res
}

/// One rendered export file as delivered over IPC. Mirrors the local API's
/// `{ filename, markdown }` object shape — the frontend deserializes into its
/// `ExportFile` struct, so raw `(String, String)` tuples (which serialize as
/// JSON arrays) would fail with "missing field `filename`" (card 132 regression,
/// found by task 201's manual workspace-export verification).
#[derive(serde::Serialize)]
struct ExportFileOut {
    filename: String,
    markdown: String,
}

fn export_files(files: Vec<(String, String)>) -> Vec<ExportFileOut> {
    files.into_iter().map(|(filename, markdown)| ExportFileOut { filename, markdown }).collect()
}

/// Renders a Markdown export of the requested scope from the *full* board
/// graph in SQLite (not the lazy-loaded UI state), so exports always cover
/// every list and card. `filter` uses the same [`CardFilter`] as the GUI, so
/// "what you see is what you export". Returns one `{ filename, markdown }`
/// object per file: a single combined board file for [`ExportFormat::Single`],
/// or one file per visible list for [`ExportFormat::Lists`]. The frontend
/// decides how to deliver them (download).
///
/// `workspace` targets another *registered* workspace database (task 6,
/// workspace-scoped export); it must already exist in Taskitty's registry — the
/// same rule as the local API's `db_for`. Without it the active database is used.
#[tauri::command]
fn export_markdown(
    board_id: i64,
    scope: ExportScope,
    format: ExportFormat,
    list_id: Option<i64>,
    task_id: Option<i64>,
    filter: CardFilter,
    workspace: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<ExportFileOut>, String> {
    let run = |conn: &mut Connection| query::markdown_export(conn, board_id, scope, format, list_id, task_id, &filter);
    match workspace.as_deref() {
        Some(path) => {
            // Explicit target: must be a registered workspace (same rule as the local API's db_for).
            let registry = crate::workspace::Registry::load(&crate::workspace::registry_file());
            if !registry.workspaces.iter().any(|known| crate::workspace::same_path_str(known, path)) {
                return Err("workspace is not registered in Taskitty".into());
            }
            let db = AppDb::open(std::path::Path::new(path)).map_err(|e| e.to_string())?;
            db.with_conn(run).map(export_files)
        }
        None => state.db.lock().unwrap_or_else(|e| e.into_inner()).with_conn(run).map(export_files),
    }
}

#[tauri::command]
fn create_board(name: String, description: Option<String>, state: State<'_, AppState>) -> Result<i64, String> {
    with_db(&state, |conn| mutate::create_board(conn, &name, description.as_deref())).map_err(|e| e.to_string())
}

/// Board layout metadata (lists + authoritative counts, no tasks) — the first
/// fetch of a lazy board open. Small even for boards with thousands of cards.
#[tauri::command]
fn board_lists(board_id: i64, state: State<'_, AppState>) -> Result<Board, String> {
    with_db(&state, |conn| query::board_lists(conn, board_id)).map_err(|e| e.to_string())
}

/// One page of a list's tasks (dense positions `offset..offset+limit`), fully
/// detailed. The returned list carries the authoritative `task_total`. With a
/// `filter` (board filter / column search) the page holds only matching cards,
/// offsets index the matches and `match_total` counts them.
#[tauri::command]
fn list_page(list_id: i64, offset: i64, limit: i64, filter: Option<taskitty_model::PageFilter>, state: State<'_, AppState>) -> Result<List, String> {
    let now_iso = db::now_utc();
    with_db(&state, |conn| query::list_page_filtered(conn, list_id, offset, limit, filter.as_ref(), &now_iso)).map_err(|e| e.to_string())
}

/// A single card with all nested data attached (shared detail path for paged
/// cards and editor/detail opens).
#[tauri::command]
fn task_detail(task_id: i64, state: State<'_, AppState>) -> Result<Task, String> {
    with_db(&state, |conn| query::task_detail(conn, task_id)).map_err(|e| e.to_string())
}

/// Resolves a comment id to its owning card (Ctrl+G "Go to" comment targets).
#[tauri::command]
fn task_for_comment(comment_id: i64, state: State<'_, AppState>) -> Result<i64, String> {
    with_db(&state, |conn| query::find_task_for_comment(conn, comment_id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_board(board_id: i64, name: String, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::rename_board(conn, board_id, &name)).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_board_description(board_id: i64, description: String, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| conn.execute("UPDATE board SET description = ? WHERE id = ?", rusqlite::params![description, board_id]))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_board_workflow_rules(board_id: i64, move_done: bool, done_list_id: i64, move_doing: bool, doing_list_id: i64, move_on_hold: bool, on_hold_list_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::save_board_workflow_rules(conn, board_id, move_done, done_list_id, move_doing, doing_list_id, move_on_hold, on_hold_list_id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_board_auto_assign_tags(board_id: i64, enabled: bool, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::set_board_auto_assign_tags(conn, board_id, enabled)).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_board_color_cards_by_first_tag(board_id: i64, enabled: bool, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::set_board_color_cards_by_first_tag(conn, board_id, enabled)).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_board(board_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::remove_board(conn, board_id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_notes(state: State<'_, AppState>) -> Result<Vec<Note>, String> {
    with_db(&state, |conn| query::list_notes(conn)).map_err(|e| e.to_string())
}

#[tauri::command]
fn create_note(title: String, content: Option<String>, state: State<'_, AppState>) -> Result<i64, String> {
    with_db(&state, |conn| mutate::create_note(conn, &title, content.as_deref())).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_note(note_id: i64, title: String, content: Option<String>, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::save_note(conn, note_id, &title, content.as_deref())).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_note(note_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::remove_note(conn, note_id)).map_err(|e| e.to_string())
}

// --- Mind map thoughts ---------------------------------------------------------

#[tauri::command]
fn list_mindmap_thoughts(state: State<'_, AppState>) -> Result<Vec<MindMapThought>, String> {
    with_db(&state, |conn| query::list_mindmap_thoughts(conn)).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Connections graph and task links (task #341)
// ---------------------------------------------------------------------------

#[tauri::command]
fn load_connection_graph(filter: taskitty_model::GraphFilter, state: State<'_, AppState>) -> Result<taskitty_model::ConnectionGraph, String> {
    with_db(&state, |conn| graph::build_graph(conn, &filter))
}

#[tauri::command]
fn list_task_links(card_id: i64, state: State<'_, AppState>) -> Result<Vec<taskitty_model::TaskLink>, String> {
    with_db_str(&state, |conn| links::list_task_links(conn, card_id))
}

#[tauri::command]
fn add_task_link(from_id: i64, to_id: i64, kind: taskitty_model::TaskLinkKind, state: State<'_, AppState>) -> Result<i64, String> {
    with_db_str(&state, |conn| links::add_task_link(conn, from_id, to_id, kind))
}

#[tauri::command]
fn remove_task_link(link_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db_str(&state, |conn| links::remove_task_link(conn, link_id))
}

#[tauri::command]
fn task_mentions(card_id: i64, state: State<'_, AppState>) -> Result<taskitty_model::TaskMentions, String> {
    with_db(&state, |conn| graph::task_mentions(conn, card_id))
}

#[tauri::command]
fn create_mindmap_thought(title: String, body: Option<String>, x: f64, y: f64, state: State<'_, AppState>) -> Result<i64, String> {
    with_db(&state, |conn| mutate::create_mindmap_thought(conn, &title, body.as_deref(), x, y)).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_mindmap_thought(thought_id: i64, title: String, body: Option<String>, parent_id: Option<i64>, x: f64, y: f64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::save_mindmap_thought(conn, thought_id, &title, body.as_deref(), parent_id, x, y)).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_mindmap_thought(thought_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::remove_mindmap_thought(conn, thought_id)).map_err(|e| e.to_string())
}

// --- Flow chart ------------------------------------------------------------------

#[tauri::command]
fn load_flow_chart(state: State<'_, AppState>) -> Result<Option<FlowChart>, String> {
    with_db(&state, |conn| query::load_flow_chart(conn)).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_flow_chart(title: String, document: Option<String>, state: State<'_, AppState>) -> Result<i64, String> {
    with_db(&state, |conn| mutate::save_flow_chart(conn, &title, document.as_deref())).map_err(|e| e.to_string())
}

/// Parses the only custom-protocol form Taskitty accepts. This deliberately
/// never treats a URI as a workspace path or a general command line.
fn launch_task_id() -> Option<i64> {
    let raw = std::env::args().nth(1)?;
    parse_taskitty_task_uri(&raw)
}

fn parse_taskitty_task_uri(raw: &str) -> Option<i64> {
    let id = raw.strip_prefix("taskitty://task/")?;
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    id.parse::<i64>().ok().filter(|id| *id > 0)
}

#[tauri::command]
fn workspace_version(state: State<'_, AppState>) -> Result<String, String> {
    with_db(&state, |conn| query::workspace_version(conn)).map_err(|e| e.to_string())
}

#[tauri::command]
fn bump_workspace_version(kind: String, state: State<'_, AppState>) -> Result<String, String> {
    with_db(&state, |conn| mutate::bump_workspace_version(conn, &kind))
        .map_err(|_| "Version bump must be major, feature, or patch.".to_string())
}

/// Workspace-owned description shown in the workspaces settings overlay.
#[tauri::command]
fn workspace_description(state: State<'_, AppState>) -> Result<String, String> {
    with_db(&state, |conn| query::workspace_description(conn))
}

/// Saves the workspace description; empty text clears it.
#[tauri::command]
fn save_workspace_description(description: String, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::set_workspace_description(conn, &description))
}

// --- Lists -------------------------------------------------------------------

#[tauri::command]
fn add_list(board_id: i64, name: String, state: State<'_, AppState>) -> Result<i64, String> {
    with_db(&state, |conn| mutate::add_list(conn, board_id, &name)).map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_list(list_id: i64, name: String, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::rename_list(conn, list_id, &name)).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_list(list_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::remove_list(conn, list_id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_list_hidden(list_id: i64, hidden: bool, state: State<'_, AppState>) -> Result<(), String> { with_db(&state, |conn| mutate::set_list_hidden(conn, list_id, hidden)).map_err(|e| e.to_string()) }

#[tauri::command]
fn set_list_color(list_id: i64, has_color: bool, color: Option<String>, state: State<'_, AppState>) -> Result<(), String> { with_db(&state, |conn| mutate::set_list_color(conn, list_id, has_color, color.as_deref())).map_err(|e| e.to_string()) }

#[tauri::command]
fn move_all_tasks(from_list_id: i64, to_list_id: i64, state: State<'_, AppState>) -> Result<usize, String> { with_db(&state, |conn| mutate::move_all_tasks(conn, from_list_id, to_list_id)).map_err(|e| e.to_string()) }

/// TEMP diagnostic: prints a frontend message to this process's stderr so it
/// can be read from the terminal that launched the app.
#[tauri::command]
fn dbg_log(msg: String) {
    eprintln!("[debug js] {msg}");
}

// --- Tasks ---------------------------------------------------------------------

#[tauri::command]
fn minimize_window(window: tauri::WebviewWindow) -> Result<(), String> { window.minimize().map_err(|e| e.to_string()) }

#[tauri::command]
fn start_window_drag(window: tauri::WebviewWindow) -> Result<(), String> { window.start_dragging().map_err(|e| e.to_string()) }

#[tauri::command]
fn toggle_window_maximized(window: tauri::WebviewWindow) -> Result<bool, String> {
    if window.is_maximized().map_err(|e| e.to_string())? { window.unmaximize().map_err(|e| e.to_string())?; } else { window.maximize().map_err(|e| e.to_string())?; }
    window.is_maximized().map_err(|e| e.to_string())
}

#[tauri::command]
fn window_is_maximized(window: tauri::WebviewWindow) -> Result<bool, String> { window.is_maximized().map_err(|e| e.to_string()) }

#[tauri::command]
fn close_window(window: tauri::WebviewWindow) -> Result<(), String> { window.close().map_err(|e| e.to_string()) }

/// Opens an http(s) link in the system default browser. Only absolute web URLs
/// are accepted — anything else is rejected before touching the process API, so
/// a rendered Markdown card can never launch local programs or file handlers.
#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let url = validate_external_url(&url)?;
    #[cfg(windows)]
    std::process::Command::new("explorer.exe")
        .arg(&url)
        .spawn()
        .map_err(|e| format!("could not open browser: {e}"))?;
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg(&url)
        .spawn()
        .map_err(|e| format!("could not open browser: {e}"))?;
    #[cfg(all(unix, not(target_os = "macos")))]
    std::process::Command::new("xdg-open")
        .arg(&url)
        .spawn()
        .map_err(|e| format!("could not open browser: {e}"))?;
    Ok(())
}

/// Accepts only absolute http/https URLs (case-insensitive scheme, no control
/// characters). Returns the trimmed URL on success.
fn validate_external_url(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err(format!("only http(s) links can be opened externally: {trimmed}"));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("link contains control characters".into());
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod external_url_tests {
    use super::{parse_taskitty_task_uri, validate_external_url};

    #[test]
    fn accepts_http_and_https() {
        assert!(validate_external_url("https://urage.net/").is_ok());
        assert!(validate_external_url("HTTP://Example.COM/x?y=1").is_ok());
        assert_eq!(
            validate_external_url("  https://a.b/c  ").unwrap(),
            "https://a.b/c"
        );
    }

    #[test]
    fn rejects_other_schemes_and_garbage() {
        for bad in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "ftp://x.example/file",
            "data:text/html,<script>alert(1)</script>",
            "mailto:x@example.com",
            "",
            "https:",
        ] {
            assert!(validate_external_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rejects_control_characters() {
        assert!(validate_external_url("https://a.b/\u{1b}[31m").is_err());
    }

    #[test]
    fn task_protocol_accepts_only_positive_decimal_ids() {
        assert_eq!(parse_taskitty_task_uri("taskitty://task/262"), Some(262));
        for invalid in ["taskitty://task/0", "taskitty://task/26x", "taskitty://task/262?workspace=x", "taskitty://workspace/C:/x"] {
            assert_eq!(parse_taskitty_task_uri(invalid), None, "{invalid}");
        }
    }
}

#[tauri::command]
fn add_task(list_id: i64, name: String, state: State<'_, AppState>) -> Result<i64, String> {
    eprintln!("[debug ipc] add_task list_id={list_id} name={name:?}");
    // Card 56: desktop-created tasks are authored by the profiled member, like comments.
    let saved = saved_profile_member(&state);
    let res = with_db(&state, |conn| {
        let author = existing_member(conn, saved);
        mutate::add_task_with_author(conn, list_id, &name, author)
    }).map_err(|e| e.to_string());
    eprintln!("[debug ipc]   -> {:?}", res);
    res
}

/// Persists scalar task edits (see `mutate::save_task`). Nested join data sent
/// by the frontend is ignored.
#[tauri::command]
fn save_task(task: Task, state: State<'_, AppState>) -> Result<(), String> {
    let expected = (!task.edited_datetime.is_empty()).then_some(task.edited_datetime.as_str());
    let saved = with_db(&state, |conn| mutate::save_task_if_current(conn, &task, expected))
        .map_err(|e| e.to_string())?;
    if saved {
        Ok(())
    } else {
        Err("task changed elsewhere; reload it before saving so no fields are overwritten".into())
    }
}

/// Partial date update for calendar drag-rescheduling: only the given start/due
/// field changes — the card is reloaded from the DB first so concurrent edits to
/// other fields are never clobbered. An empty value clears that date.
#[tauri::command]
fn set_card_date(task_id: i64, field: String, value: String, state: State<'_, AppState>) -> Result<(), String> {
    if field != "start" && field != "due" { return Err(format!("unknown date field {field}")); }
    with_db(&state, |conn| {
        let mut task = query::task_detail(conn, task_id)?;
        if field == "start" {
            task.has_start_date = !value.is_empty();
            task.start_datetime = (!value.is_empty()).then_some(value);
        } else {
            task.has_due_date = !value.is_empty();
            task.due_datetime = (!value.is_empty()).then_some(value);
        }
        mutate::save_task(conn, &task)
    }).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_task(task_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::delete_task(conn, task_id)).map_err(|e| e.to_string())
}
#[tauri::command]
fn copy_task(task_id: i64, state: State<'_, AppState>) -> Result<i64, String> { with_db(&state, |conn| mutate::copy_task(conn, task_id)).map_err(|e| e.to_string()) }
/// Duplicates a list (cards with checklists, comments, attachments, tags and
/// members) right after the original (card 246). Returns the new list id.
#[tauri::command]
fn copy_list(list_id: i64, state: State<'_, AppState>) -> Result<i64, String> { with_db(&state, |conn| xworkspace::copy_list(conn, list_id, None)) }
/// Duplicates a whole board (tags, lists, members, cards, workflow rules) as
/// "<name> (copy)" (card 246). Returns the new board id.
#[tauri::command]
fn copy_board(board_id: i64, state: State<'_, AppState>) -> Result<i64, String> { with_db(&state, |conn| xworkspace::copy_board(conn, board_id)) }
#[tauri::command]
fn remove_all_checklists(task_id: i64, state: State<'_, AppState>) -> Result<usize, String> { with_db(&state, |conn| mutate::remove_all_checklists(conn, task_id)).map_err(|e| e.to_string()) }
#[tauri::command]
fn remove_all_tags_from_card(task_id: i64, state: State<'_, AppState>) -> Result<usize, String> { with_db(&state, |conn| mutate::remove_all_tags_from_card(conn, task_id)).map_err(|e| e.to_string()) }

#[tauri::command]
fn set_task_hidden(task_id: i64, hidden: bool, state: State<'_, AppState>) -> Result<(), String> { with_db(&state, |conn| mutate::set_task_hidden(conn, task_id, hidden)).map_err(|e| e.to_string()) }

/// Toggles `done` (stamps `done_datetime`). Returns the new state.
#[tauri::command]
fn toggle_done(task_id: i64, state: State<'_, AppState>) -> Result<bool, String> {
    with_db(&state, |conn| mutate::toggle_done(conn, task_id)).map_err(|e| e.to_string())
}

/// Toggles the card's "doing" flag (board auto-move rules apply). Returns new state.
#[tauri::command]
fn toggle_doing(task_id: i64, state: State<'_, AppState>) -> Result<bool, String> {
    with_db(&state, |conn| mutate::toggle_card_flag(conn, task_id, mutate::CardFlag::Doing)).map_err(|e| e.to_string())
}

/// Toggles the card's "on hold" flag (board auto-move rules apply). Returns new state.
#[tauri::command]
fn toggle_on_hold(task_id: i64, state: State<'_, AppState>) -> Result<bool, String> {
    with_db(&state, |conn| mutate::toggle_card_flag(conn, task_id, mutate::CardFlag::OnHold)).map_err(|e| e.to_string())
}

/// Toggles the card's released state and stamps `released_datetime`.
#[tauri::command]
fn toggle_released(task_id: i64, state: State<'_, AppState>) -> Result<bool, String> {
    with_db(&state, |conn| mutate::toggle_released(conn, task_id)).map_err(|e| e.to_string())
}

/// Moves a card to `to_list_id` at dense index `position` (None => end).
#[tauri::command]
fn move_task(task_id: i64, to_list_id: i64, position: Option<i64>, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::move_task(conn, task_id, to_list_id, position)).map_err(|e| e.to_string())
}

// --- Attachments -----------------------------------------------------------------

/// All attachments linked to the card, with file bytes for previews.
#[tauri::command]
fn card_attachments(task_id: i64, state: State<'_, AppState>) -> Result<Vec<Attachment>, String> {
    with_db(&state, |conn| query::card_attachments(conn, task_id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn card_cover(task_id: i64, state: State<'_, AppState>) -> Result<Option<Attachment>, String> { with_db(&state, |conn| query::card_cover(conn, task_id)).map_err(|e| e.to_string()) }

/// Stores `data_b64` (base64 payload of a FileReader data URL) as an attachment on
/// the card; uploads accumulate (card 122). When the bytes sniff as a known image
/// format, the new attachment becomes the card's cover by default (card 213);
/// non-image files leave any existing cover untouched. Returns the new id.
#[tauri::command]
fn add_attachment(card_id: i64, name: String, data_b64: String, state: State<'_, AppState>) -> Result<i64, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let data = STANDARD.decode(data_b64.trim()).map_err(|e| format!("invalid attachment payload: {e}"))?;
    with_db(&state, |conn| mutate::add_attachment_with_default_cover(conn, card_id, &name, &data)).map_err(|e| e.to_string())
}

/// All attachments linked to any comment on the card, keyed by comment id.
#[tauri::command]
fn task_comment_attachments(task_id: i64, state: State<'_, AppState>) -> Result<Vec<(i64, Attachment)>, String> {
    with_db(&state, |conn| query::task_comment_attachments(conn, task_id)).map_err(|e| e.to_string())
}

/// Stores `data_b64` (base64 payload of a picked file) as an attachment linked to the
/// comment. Comment uploads accumulate and never touch card attachments. Returns the new id.
#[tauri::command]
fn add_comment_attachment(comment_id: i64, name: String, data_b64: String, state: State<'_, AppState>) -> Result<i64, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let data = STANDARD.decode(data_b64.trim()).map_err(|e| format!("invalid attachment payload: {e}"))?;
    with_db(&state, |conn| mutate::add_comment_attachment(conn, comment_id, &name, &data)).map_err(|e| e.to_string())
}

const MAX_TRANSCRIPTION_AUDIO_BYTES: usize = 20 * 1024 * 1024;

fn comfy_base_url(value: &str) -> Result<String, String> {
    let mut url = reqwest::Url::parse(value.trim())
        .map_err(|error| format!("invalid ComfyUI URL: {error}"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("ComfyUI URL must be an absolute http(s) URL".into());
    }
    let path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&path);
    Ok(url.to_string().trim_end_matches('/').to_string())
}

fn uploaded_audio_name(upload: &Value) -> Result<String, String> {
    let name = upload.get("name").and_then(Value::as_str).ok_or("ComfyUI upload returned no file name")?;
    let subfolder = upload.get("subfolder").and_then(Value::as_str).unwrap_or_default().trim_matches('/');
    Ok(if subfolder.is_empty() { name.into() } else { format!("{subfolder}/{name}") })
}

fn transcript_from_history(history: &Value, prompt_id: &str) -> Option<String> {
    history.get(prompt_id)?.get("outputs")?.get("98")?.get("text")?.as_array()?
        .iter().find_map(Value::as_str).map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned)
}

/// Uploads a user-recorded WebM clip to the user-selected ComfyUI service and
/// runs the checked-in `audio/stt/stt.json` graph (LoadAudio -> Apply Whisper).
#[tauri::command]
async fn transcribe_audio(comfy_url: String, data_b64: String) -> Result<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let base_url = comfy_base_url(&comfy_url)?;
    let audio = STANDARD.decode(data_b64.trim()).map_err(|_| "recorded audio is not valid base64")?;
    if audio.is_empty() { return Err("recorded audio is empty".into()); }
    if audio.len() > MAX_TRANSCRIPTION_AUDIO_BYTES { return Err("recorded audio exceeds the 20 MB transcription limit".into()); }
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(90)).build()
        .map_err(|error| format!("could not create ComfyUI client: {error}"))?;
    let part = reqwest::multipart::Part::bytes(audio).file_name("taskitty-recording.webm")
        .mime_str("audio/webm").map_err(|error| format!("could not prepare audio upload: {error}"))?;
    // ComfyUI 0.3.50 uses its shared input-file route for audio too. The
    // dedicated `/upload/audio` route exists in some extensions but returns
    // 405 on the user's stock server; LoadAudio reads this shared input path.
    let upload = client.post(format!("{base_url}/upload/image"))
        .multipart(reqwest::multipart::Form::new().part("image", part)).send().await
        .map_err(|error| format!("ComfyUI audio upload failed: {error}"))?
        .error_for_status().map_err(|error| format!("ComfyUI rejected the audio upload: {error}"))?
        .json::<Value>().await.map_err(|error| format!("invalid ComfyUI upload response: {error}"))?;
    let audio_name = uploaded_audio_name(&upload)?;
    // Mirror the supplied stt.json, including PreviewAny output nodes. ComfyUI
    // rejects a graph that has no output node even when Whisper itself is valid.
    let prompt = json!({ "prompt": {
        "106": { "class_type": "LoadAudio", "inputs": { "audio": audio_name } },
        "98": { "class_type": "Apply Whisper", "inputs": { "audio": ["106", 0], "model": "large-v3-turbo", "language": "English", "prompt": "" } },
        "99": { "class_type": "PreviewAny", "inputs": { "source": ["98", 0] } },
        "100": { "class_type": "PreviewAny", "inputs": { "source": ["98", 1] } }
    }});
    let queued_response = client.post(format!("{base_url}/prompt")).json(&prompt).send().await
        .map_err(|error| format!("could not queue Whisper transcription: {error}"))?;
    if !queued_response.status().is_success() {
        let status = queued_response.status();
        let detail = queued_response.text().await.unwrap_or_default();
        return Err(format!("ComfyUI rejected the Whisper workflow ({status}): {detail}"));
    }
    let queued = queued_response.json::<Value>().await.map_err(|error| format!("invalid ComfyUI queue response: {error}"))?;
    let prompt_id = queued.get("prompt_id").and_then(Value::as_str).ok_or("ComfyUI queue response contained no prompt id")?;
    for _ in 0..90 {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let history = client.get(format!("{base_url}/history/{prompt_id}")).send().await
            .map_err(|error| format!("could not read Whisper result: {error}"))?
            .error_for_status().map_err(|error| format!("ComfyUI history request failed: {error}"))?
            .json::<Value>().await.map_err(|error| format!("invalid ComfyUI history response: {error}"))?;
        if let Some(text) = transcript_from_history(&history, prompt_id) { return Ok(text); }
        if history.get(prompt_id).is_some() { return Err("Whisper completed without a text result".into()); }
    }
    Err("Whisper transcription did not finish within 90 seconds".into())
}

/// Explicit, bounded LAN discovery for the Settings UI. It never runs at
/// startup and only probes the standard ComfyUI port in a user-provided /24.
#[tauri::command]
async fn scan_comfyui_instances(subnet_prefix: String) -> Result<Vec<String>, String> {
    let octets: Vec<&str> = subnet_prefix.trim().split('.').collect();
    if octets.len() != 3 || octets.iter().any(|octet| octet.parse::<u8>().is_err()) {
        return Err("enter a /24 prefix such as 192.168.1".into());
    }
    let prefix = octets.join(".");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_millis(750))
        .build()
        .map_err(|error| format!("could not create network scanner: {error}"))?;
    let mut found = Vec::new();
    for start in (1u16..255).step_by(16) {
        let mut probes = tokio::task::JoinSet::new();
        for host in start..(start + 16).min(255) {
            let client = client.clone();
            let endpoint = format!("http://{prefix}.{host}:8188");
            probes.spawn(async move {
                let response = client.get(format!("{endpoint}/system_stats")).send().await.ok()?;
                response.error_for_status().ok()?.json::<Value>().await.ok()?;
                Some(endpoint)
            });
        }
        while let Some(result) = probes.join_next().await {
            if let Ok(Some(endpoint)) = result { found.push(endpoint); }
        }
    }
    Ok(found)
}

#[tauri::command]
fn remove_attachment(attachment_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::remove_attachment(conn, attachment_id)).map_err(|e| e.to_string())
}

/// Explicit user action: backup first, then convert legacy BLOB bytes into
/// verified workspace-relative sidecar objects.
#[tauri::command]
fn migrate_attachments_to_filesystem(state: State<'_, AppState>) -> Result<AttachmentMigrationResult, String> {
    let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
    let source = db.path.clone();
    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    let backup = source.with_extension(format!("before-attachment-migration-{stamp}.sqlite"));
    std::fs::copy(&source, &backup).map_err(|e| format!("could not create attachment migration backup {}: {e}", backup.display()))?;
    let migrated = db.with_conn(crate::attachment_store::migrate_embedded_blobs)
        .map_err(|e| format!("attachment migration failed; original database is at {}: {e}", source.display()))?;
    Ok(AttachmentMigrationResult { migrated, backup_path: backup.to_string_lossy().into_owned() })
}

#[tauri::command]
fn save_attachment_metadata(attachment: Attachment, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::save_attachment_metadata(conn, &attachment)).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_card_cover(task_id: i64, attachment_id: Option<i64>, state: State<'_, AppState>) -> Result<(), String> { with_db(&state, |conn| mutate::set_card_cover(conn, task_id, attachment_id)).map_err(|e| e.to_string()) }

// --- Media library (card 71) -----------------------------------------------------
/// Unlinked image attachments available to the blog studio as reusable covers.
#[tauri::command]
fn list_media(state: State<'_, AppState>) -> Result<Vec<MediaItem>, String> {
    with_db(&state, |conn| query::media_library(conn)).map_err(|e| e.to_string())
}

/// Stores `data_b64` (base64 payload of a picked image) as a new media-library
/// item. Only known image formats are accepted; the row stays unlinked so it can
/// be reused by any post. Returns the new attachment id.
#[tauri::command]
fn upload_media(name: String, data_b64: String, state: State<'_, AppState>) -> Result<i64, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let data = STANDARD.decode(data_b64.trim()).map_err(|e| format!("invalid media payload: {e}"))?;
    if data.is_empty() { return Err("media file is empty".into()); }
    if data.len() > 20 * 1024 * 1024 { return Err("image exceeds the 20 MiB limit".into()); }
    if query::image_mime(&data).is_none() {
        return Err("only image files (PNG, JPEG, GIF or WebP) can be added to the media library".into());
    }
    with_db(&state, |conn| mutate::add_media_item(conn, &name, &data)).map_err(|e| e.to_string())
}

/// One media item's stored bytes as a data URL for thumbnail previews and inline
/// publishing. `None` when the id is unknown or no longer part of the library.
#[tauri::command]
fn media_preview(attachment_id: i64, state: State<'_, AppState>) -> Result<Option<String>, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    with_db(&state, |conn| query::media_bytes(conn, attachment_id))
        .map_err(|e| e.to_string())
        .map(|item| item.map(|(_, file)| format!("data:{};base64,{}", query::image_mime(&file).unwrap_or("application/octet-stream"), STANDARD.encode(file))))
}

/// Removes a media-library item (refused while it is still linked to cards,
/// comments or notes).
#[tauri::command]
fn remove_media(attachment_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::remove_media_item(conn, attachment_id))
        .map_err(|e| e.to_string())?
        .then(|| ()).ok_or_else(|| "media item not found".to_string())
}

// --- Checklists / todos ----------------------------------------------------------

#[tauri::command]
fn add_checklist(card_id: i64, name: String, state: State<'_, AppState>) -> Result<i64, String> {
    with_db(&state, |conn| mutate::add_checklist(conn, card_id, &name)).map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_checklist(checklist_id: i64, name: String, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::rename_checklist(conn, checklist_id, &name)).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_checklist(checklist_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::remove_checklist(conn, checklist_id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn add_todo(checklist_id: i64, name: String, state: State<'_, AppState>) -> Result<i64, String> {
    with_db(&state, |conn| mutate::add_todo(conn, checklist_id, &name)).map_err(|e| e.to_string())
}

#[tauri::command]
fn toggle_todo(todo_id: i64, state: State<'_, AppState>) -> Result<bool, String> {
    with_db(&state, |conn| mutate::toggle_todo(conn, todo_id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_todo(todo_id: i64, name: String, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::rename_todo(conn, todo_id, &name)).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_todo(todo_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::remove_todo(conn, todo_id)).map_err(|e| e.to_string())
}

// --- Comments ---------------------------------------------------------------------

/// The member the user marked as their profile in the active workspace (registry).
fn saved_profile_member(state: &State<'_, AppState>) -> Option<i64> {
    let path = state.db.lock().unwrap_or_else(|e| e.into_inner()).path.clone();
    workspace::Registry::load(&workspace::registry_file()).my_member_for(path.to_string_lossy().as_ref())
}

/// `id` when that member still exists in this workspace (a stale profile id
/// leaves the author unset instead of pointing at a missing member).
fn existing_member(conn: &Connection, id: Option<i64>) -> Option<i64> {
    id.filter(|id| {
        conn.query_row("SELECT COUNT(*) FROM member WHERE id = ?", [id], |r| r.get::<_, i64>(0))
            .is_ok_and(|count| count > 0)
    })
}

#[tauri::command]
fn add_comment(card_id: i64, message: String, state: State<'_, AppState>) -> Result<i64, String> {
    // Attribute the comment to the member the user marked as their profile in
    // this workspace; unset or stale profiles leave the author empty.
    let saved = saved_profile_member(&state);
    with_db(&state, |conn| {
        let author = existing_member(conn, saved);
        mutate::add_comment_with_author(conn, card_id, &message, author)
    }).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_comment(comment_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::delete_comment(conn, comment_id))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn edit_comment(comment_id: i64, message: String, state: State<'_, AppState>) -> Result<(), String> {
    let message = message.trim();
    if message.is_empty() { return Err("Comment cannot be empty".into()); }
    with_db(&state, |conn| mutate::edit_comment(conn, comment_id, message))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Opens a focused, independent WebView for a card's comments. The URL only
/// carries the app entrypoint; ids arrive through an initialization script so
/// Tauri never has to resolve `index.html?…` as an application asset.
#[tauri::command]
fn open_comments_window(app: AppHandle, card_id: i64, board_id: i64) -> Result<(), String> {
    let label = format!("comments-card-{card_id}");
    if let Some(window) = app.get_webview_window(&label) {
        window.set_focus().map_err(|e| e.to_string())?;
        return Ok(());
    }
    let payload = serde_json::json!({ "taskId": card_id, "boardId": board_id });
    let init_script = format!(
        "window.__TASKITTY_COMMENTS_POPOUT = {};",
        serde_json::to_string(&payload).map_err(|error| error.to_string())?,
    );
    WebviewWindowBuilder::new(&app, label, WebviewUrl::App("index.html".into()))
        .title("Taskitty comments")
        .inner_size(500.0, 680.0)
        .min_inner_size(360.0, 360.0)
        .resizable(true)
        .closable(true)
        .visible(true)
        .center()
        .initialization_script(&init_script)
        .build()
        .map(|window| {
            let _ = window.show();
            let _ = window.set_focus();
        })
        .map_err(|e| e.to_string())
}

// --- Tags ----------------------------------------------------------------------------

#[tauri::command]
fn create_tag(board_id: i64, name: String, color: Option<String>, state: State<'_, AppState>) -> Result<i64, String> {
    with_db(&state, |conn| mutate::create_tag(conn, board_id, &name, color.as_deref())).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_tag(tag: taskitty_model::Tag, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::save_tag(conn, &tag)).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_tag(tag_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::remove_tag(conn, tag_id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn add_tag_to_card(card_id: i64, tag_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::add_tag_to_card(conn, card_id, tag_id)).map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_tag_from_card(card_id: i64, tag_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::remove_tag_from_card(conn, card_id, tag_id)).map_err(|e| e.to_string())
}

// --- Members -----------------------------------------------------------------------

#[tauri::command]
fn list_members(state: State<'_, AppState>) -> Result<Vec<Member>, String> {
    with_db(&state, |conn| mutate::list_members(conn)).map_err(|e| e.to_string())
}

#[tauri::command]
fn create_member(name: String, description: Option<String>, state: State<'_, AppState>) -> Result<i64, String> {
    with_db(&state, |conn| mutate::create_member(conn, &name, description.as_deref())).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_member(id: i64, name: String, description: Option<String>, state: State<'_, AppState>) -> Result<usize, String> {
    with_db(&state, |conn| mutate::save_member(conn, id, &name, description.as_deref())).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_member(id: i64, state: State<'_, AppState>) -> Result<usize, String> {
    with_db(&state, |conn| mutate::remove_member(conn, id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_member_avatar(id: i64, avatar: Option<Vec<u8>>, state: State<'_, AppState>) -> Result<usize, String> {
    with_db(&state, |conn| mutate::save_member_avatar(conn, id, avatar.as_deref())).map_err(|e| e.to_string())
}

// --- Card ↔ member links -------------------------------------------------------

#[tauri::command]
fn add_member_to_card(card_id: i64, member_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::add_member_to_card(conn, card_id, member_id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_member_from_card(card_id: i64, member_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::remove_member_from_card(conn, card_id, member_id)).map_err(|e| e.to_string())
}

// --- Board ↔ member links -------------------------------------------------------

#[tauri::command]
fn add_member_to_board(board_id: i64, member_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::add_member_to_board(conn, board_id, member_id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_member_from_board(board_id: i64, member_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::remove_member_from_board(conn, board_id, member_id)).map_err(|e| e.to_string())
}

// --- Profile ("my member") ------------------------------------------------------

/// The member the user marked as their own in the active workspace (if any),
/// including the avatar BLOB for the profile preview. A remembered id whose
/// member was deleted reports `None` instead of a stale record.
#[tauri::command]
fn get_my_member(state: State<'_, AppState>) -> Result<Option<Member>, String> {
    let path = state.db.lock().unwrap_or_else(|e| e.into_inner()).path.clone();
    let id = workspace::Registry::load(&workspace::registry_file())
        .my_member_for(path.to_string_lossy().as_ref());
    match id {
        Some(id) => with_db(&state, |conn| mutate::get_member(conn, id)).map_err(|e| e.to_string()),
        None => Ok(None),
    }
}

/// Remembers (or clears with `None`) which member of the active workspace is
/// "me". The choice persists per workspace in workspaces.json and drives the
/// profile surface plus comment attribution.
#[tauri::command]
fn set_my_member(member_id: Option<i64>, state: State<'_, AppState>) -> Result<(), String> {
    let path = state.db.lock().unwrap_or_else(|e| e.into_inner()).path.clone();
    if let Some(id) = member_id {
        let known: i64 = with_db(&state, |conn| conn.query_row(
            "SELECT COUNT(*) FROM member WHERE id = ?", [id], |r| r.get::<_, i64>(0),
        )).map_err(|e| e.to_string())?;
        if known == 0 { return Err("member not found in this workspace".into()); }
    }
    let mut reg = workspace::Registry::load(&workspace::registry_file());
    reg.set_my_member(path.to_string_lossy().as_ref(), member_id);
    reg.save(&workspace::registry_file()).map_err(|e| e)
}

/// Every @mention of a member across card titles/descriptions, checklist
/// names/items and comments — newest first. The profile "Mentions" tab uses this
/// for both the own-profile and viewed-member cases (the id comes from the
/// clicked `.tk-mention` span or the profile header).
#[tauri::command]
fn get_member_mentions(member_id: i64, state: State<'_, AppState>) -> Result<Vec<MentionEntry>, String> {
    with_db(&state, |conn| query::get_member_mentions(conn, member_id)).map_err(|e| e.to_string())
}

// --- List ordering (Unity: MoveListPanel / list drag & drop) ---------------------

#[tauri::command]
fn move_list(list_id: i64, before_list_id: Option<i64>, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::move_list(conn, list_id, before_list_id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn move_list_to_board(list_id: i64, board_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::move_list_to_board(conn, list_id, board_id)).map_err(|e| e.to_string())
}

/// Reorders sidebar boards (insert before `before_board_id`, or at the end when None).
#[tauri::command]
fn move_board(board_id: i64, before_board_id: Option<i64>, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::move_board(conn, board_id, before_board_id)).map_err(|e| e.to_string())
}

// --- Milestones (Unity: UR_TkMilestonesPanel) ------------------------------------

#[tauri::command]
fn list_milestones(state: State<'_, AppState>) -> Result<Vec<MilestoneCategory>, String> {
    with_db(&state, |conn| query::load_milestones(conn)).map_err(|e| e.to_string())
}

#[tauri::command]
fn add_milestone_category(name: String, state: State<'_, AppState>) -> Result<i64, String> {
    with_db(&state, |conn| mutate::add_milestone_category(conn, &name)).map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_milestone_category(category_id: i64, name: String, color: Option<String>, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::update_milestone_category(conn, category_id, &name, color.as_deref())).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_milestone_category(category_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::remove_milestone_category(conn, category_id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn add_milestone(category_id: i64, name: String, state: State<'_, AppState>) -> Result<i64, String> {
    with_db(&state, |conn| mutate::add_milestone(conn, category_id, &name)).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_milestone(milestone: Milestone, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::save_milestone(conn, &milestone)).map_err(|e| e.to_string())
}

#[tauri::command]
fn toggle_milestone_done(milestone_id: i64, state: State<'_, AppState>) -> Result<bool, String> {
    with_db(&state, |conn| mutate::toggle_milestone_done(conn, milestone_id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_milestone(milestone_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::remove_milestone(conn, milestone_id)).map_err(|e| e.to_string())
}

/// Imports a default-milestone template (categories + milestones) in one
/// transaction. Returns the number of created milestones.
#[tauri::command]
fn import_milestones(categories: Vec<TemplateCategory>, state: State<'_, AppState>) -> Result<usize, String> {
    with_db(&state, |conn| mutate::import_milestones(conn, &categories)).map_err(|e| e.to_string())
}

// --- Card ↔ milestone links --------------------------------------------------------

#[tauri::command]
fn link_card_to_milestone(card_id: i64, milestone_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::link_card_to_milestone(conn, card_id, milestone_id)).map_err(|e| e.to_string())
}

#[tauri::command]
fn unlink_card_from_milestone(card_id: i64, milestone_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| mutate::unlink_card_from_milestone(conn, card_id, milestone_id)).map_err(|e| e.to_string())
}

// --- Calendar & report data ----------------------------------------------------------
// (Unity: UR_TkCalendarViewPanel / UR_TkProgressReporterViewPanel)

#[tauri::command]
fn calendar_tasks(
    from: String,
    to: String,
    board_ids: Option<Vec<i64>>,
    tag_ids: Option<Vec<i64>>,
    member_ids: Option<Vec<i64>>,
    state: State<'_, AppState>,
) -> Result<Vec<CalendarTask>, String> {
    let (b, t, m) = (board_ids.unwrap_or_default(), tag_ids.unwrap_or_default(), member_ids.unwrap_or_default());
    with_db(&state, |conn| query::calendar_tasks(conn, &from, &to, &b, &t, &m)).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_all_tags(state: State<'_, AppState>) -> Result<Vec<Tag>, String> {
    with_db(&state, |conn| query::list_all_tags(conn)).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_report_tasks(state: State<'_, AppState>) -> Result<Vec<ReportTask>, String> {
    with_db(&state, |conn| query::get_report_tasks(conn)).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_outlook_tasks(state: State<'_, AppState>) -> Result<Vec<OutlookTask>, String> {
    with_db(&state, |conn| query::get_outlook_tasks(conn)).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Workspaces (each workspace is one Taskitty SQLite database file)
// ---------------------------------------------------------------------------

/// All known workspaces; the default database is always first, `active` marks
/// the one currently open in this app instance.
#[tauri::command]
fn list_workspaces(state: State<'_, AppState>) -> Vec<workspace::WorkspaceEntry> {
    let reg_file = workspace::registry_file();
    let reg = workspace::Registry::load(&reg_file);
    let db_guard = state.db.lock().unwrap_or_else(|e| e.into_inner());
    reg.workspaces.iter().map(|p| workspace::entry_for(&reg, p, &db_guard.path)).collect()
}

/// Recursively collects `.sqlite` / `.taskitty` files under `dir_path`.
#[tauri::command]
fn scan_dir_for_dbs(dir_path: String) -> Result<Vec<String>, String> {
    let dir = std::path::PathBuf::from(dir_path.trim());
    workspace::scan_dir_for_dbs(&dir).map(|v| v.into_iter().map(|p| p.to_string_lossy().into_owned()).collect())
}

/// Lists one folder for the workspace browser (empty path = current directory).
#[tauri::command]
fn list_dir(dir_path: String) -> Result<workspace::DirListing, String> {
    workspace::list_dir(&dir_path)
}

/// Registers an existing Taskitty database without switching to it. The file
/// must already carry the core Taskitty tables (see `validate_taskitty_db`).
#[tauri::command]
fn add_workspace(path: String, state: State<'_, AppState>) -> Result<workspace::WorkspaceEntry, String> {
    // Holding the handle serializes registry edits between concurrent commands.
    let db_guard = state.db.lock().unwrap_or_else(|e| e.into_inner());
    let p = std::path::PathBuf::from(path.trim());
    workspace::validate_taskitty_db(&p)?;
    let reg_file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&reg_file);
    let path_str = p.to_string_lossy().into_owned();
    if !reg.workspaces.iter().any(|x| workspace::same_path_str(x, &path_str)) {
        reg.workspaces.push(path_str.clone());
    }
    workspace::unsuppress_workspace(&mut reg, &path_str);
    reg.save(&reg_file)?; // backfills the new workspace's stable alias before writing
    Ok(workspace::entry_for(&reg, &path_str, &db_guard.path))
}

/// Creates a new empty workspace database in the data directory and registers it.
#[tauri::command]
fn create_workspace(name: String, state: State<'_, AppState>) -> Result<workspace::WorkspaceEntry, String> {
    let db_guard = state.db.lock().unwrap_or_else(|e| e.into_inner());
    let safe_name = workspace::sanitize_workspace_name(&name);
    let path = workspace::data_dir().join(format!("{safe_name}.sqlite"));
    if !path.exists() {
        // `AppDb::open` applies the Unity DDL, so a fresh file becomes a valid workspace.
        AppDb::open(&path).map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    } else {
        // File already there: only adopt it when it really is a Taskitty database.
        workspace::validate_taskitty_db(&path)?;
    }
    let reg_file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&reg_file);
    let path_str = path.to_string_lossy().into_owned();
    if !reg.workspaces.iter().any(|x| workspace::same_path_str(x, &path_str)) {
        reg.workspaces.push(path_str.clone());
    }
    workspace::unsuppress_workspace(&mut reg, &path_str);
    reg.save(&reg_file)?; // backfills the new workspace's stable alias before writing
    Ok(workspace::entry_for(&reg, &path_str, &db_guard.path))
}

/// Connects to a PostgreSQL workspace, creating its tables when it is empty.
fn open_postgres(url: &str, password: Option<&str>) -> Result<(String, Option<String>, AppDb), String> {
    let (reference, in_url) = pg_workspace::split_password(url)?;
    let password = password.filter(|p| !p.is_empty()).map(str::to_string).or(in_url);
    let target = AppDb::open_postgres(&reference, password.as_deref())?;
    Ok((reference, password, target))
}

/// Remembers a PostgreSQL workspace once it is ready. The password goes to the
/// OS vault; the registry keeps only the URL.
fn register_postgres(reference: &str, password: Option<&str>, name: Option<&str>) -> Result<(), String> {
    if let Some(password) = password {
        pg_workspace::save_password(reference, password)?;
    }
    let reg_file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&reg_file);
    if !reg.workspaces.iter().any(|known| workspace::same_path_str(known, reference)) {
        reg.workspaces.push(reference.to_string());
    }
    workspace::unsuppress_workspace(&mut reg, reference);
    if let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) {
        workspace::set_display_name(&mut reg, reference, name)?;
    }
    reg.save(&reg_file)
}

/// Adds a PostgreSQL database as a workspace.
#[tauri::command]
fn add_postgres_workspace(url: String, password: Option<String>, name: Option<String>, state: State<'_, AppState>) -> Result<workspace::WorkspaceEntry, String> {
    let (reference, password, _) = open_postgres(&url, password.as_deref())?;
    register_postgres(&reference, password.as_deref(), name.as_deref())?;
    let db_guard = state.db.lock().unwrap_or_else(|e| e.into_inner());
    let reg = workspace::Registry::load(&workspace::registry_file());
    Ok(workspace::entry_for(&reg, &reference, &db_guard.path))
}

/// Copies the SQLite workspace at `source` into an empty PostgreSQL database and
/// registers it. The source stays as it was, so the copy can be tried safely.
#[tauri::command]
fn copy_workspace_to_postgres(source: String, url: String, password: Option<String>, name: Option<String>, state: State<'_, AppState>) -> Result<workspace::WorkspaceEntry, String> {
    let source_path = std::path::PathBuf::from(source.trim());
    if sql::is_postgres_url(source.trim()) {
        return Err("This workspace is already on PostgreSQL.".into());
    }
    workspace::validate_taskitty_db(&source_path)?;
    let (reference, password, target) = open_postgres(&url, password.as_deref())?;
    pg_workspace::copy_sqlite_to_postgres(&source_path, &target)?;
    register_postgres(&reference, password.as_deref(), name.as_deref())?;
    let db_guard = state.db.lock().unwrap_or_else(|e| e.into_inner());
    let reg = workspace::Registry::load(&workspace::registry_file());
    Ok(workspace::entry_for(&reg, &reference, &db_guard.path))
}

/// Duplicates a registered workspace into a new, independent local workspace
/// next to the other data files (card 312): a `VACUUM INTO` snapshot, named
/// "<name> (copy)", registered in the same group. Online caches become plain
/// local copies (their link lives in the cache location, not the database).
#[tauri::command]
fn duplicate_workspace(path: String, state: State<'_, AppState>) -> Result<workspace::WorkspaceEntry, String> {
    let db_guard = state.db.lock().unwrap_or_else(|e| e.into_inner());
    let source = std::path::PathBuf::from(path.trim());
    if sql::is_postgres_url(path.trim()) {
        return Err("A PostgreSQL workspace cannot be duplicated here. Back it up with pg_dump.".into());
    }
    workspace::validate_taskitty_db(&source)?;
    let dest = workspace::copy_destination(&workspace::data_dir(), &source);
    if workspace::same_path_str(&db_guard.path.to_string_lossy(), &source.to_string_lossy()) {
        db_guard.with_conn(|conn| Ok::<_, rusqlite::Error>(workspace::snapshot_database(conn, &dest))).map_err(|e| e.to_string())??;
    } else {
        let conn = Connection::open(&source).map_err(|e| format!("cannot open {}: {e}", source.display()))?;
        workspace::snapshot_database(&conn, &dest)?;
    }
    let reg_file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&reg_file);
    let source_str = source.to_string_lossy().into_owned();
    let dest_str = dest.to_string_lossy().into_owned();
    let source_name = workspace::entry_for(&reg, &source_str, &db_guard.path).name;
    reg.workspaces.push(dest_str.clone());
    if let Some(group) = reg.group_of.iter().find(|(known, _)| workspace::same_path_str(known, &source_str)).map(|(_, g)| *g) {
        reg.group_of.insert(dest_str.clone(), group);
    }
    workspace::set_display_name(&mut reg, &dest_str, &format!("{source_name} (copy)"))?;
    reg.save(&reg_file)?; // backfills the copy's own stable alias
    Ok(workspace::entry_for(&reg, &dest_str, &db_guard.path))
}

/// Opens `path` as the active workspace (registering it first when needed).
/// The whole board graph, milestones and members then come from that database.
#[tauri::command]
fn switch_workspace(path: String, state: State<'_, AppState>) -> Result<workspace::WorkspaceEntry, String> {
    let p = std::path::PathBuf::from(path.trim());
    // Validate before touching the live connection so a bad file can never leave
    // the app without an open database.
    workspace::validate_taskitty_db(&p)?;

    let mut db_guard = state.db.lock().unwrap_or_else(|e| e.into_inner());
    if workspace::same_path_str(&db_guard.path.to_string_lossy(), &p.to_string_lossy()) {
        // Already active: just report it, no registry churn.
        let reg = workspace::Registry::load(&workspace::registry_file());
        return Ok(workspace::entry_for(&reg, p.to_string_lossy().as_ref(), &db_guard.path));
    }
    let new_db = AppDb::open(&p).map_err(|e| format!("cannot open {}: {e}", p.display()))?;
    *db_guard = new_db;

    let reg_file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&reg_file);
    let path_str = p.to_string_lossy().into_owned();
    if !reg.workspaces.iter().any(|x| workspace::same_path_str(x, &path_str)) {
        reg.workspaces.push(path_str.clone());
    }
    workspace::unsuppress_workspace(&mut reg, &path_str);
    reg.active = Some(path_str.clone());
    reg.save(&reg_file)?; // backfills the new workspace's stable alias before writing
    Ok(workspace::entry_for(&reg, p.to_string_lossy().as_ref(), &db_guard.path))
}

/// Sanitized shared-service profile. Its token stays in the OS credential
/// store; the frontend only learns whether one exists.
#[tauri::command]
fn online_service_settings() -> online_workspace::OnlineServiceSettings {
    online_workspace::settings()
}

/// Saves a shared-service URL plus an optional bearer token. Tokens are placed
/// in the OS credential store, not in the workspace registry or IPC response.
#[tauri::command]
fn save_online_service_settings(
    base_url: String,
    token: Option<String>,
) -> Result<online_workspace::OnlineServiceSettings, String> {
    online_workspace::save_settings(base_url, token)
}

/// Email/password sign-in for the public service. The password is immediately
/// exchanged for a 12-hour token and is never written to disk by desktop.
#[tauri::command]
async fn login_online_service(
    base_url: String,
    email: String,
    password: String,
    remember_mode: String,
) -> Result<online_workspace::OnlineServiceSettings, String> {
    online_workspace::login_and_save(base_url, email, password, remember_mode).await
}

#[tauri::command]
fn online_saved_login(base_url: String) -> Option<online_workspace::RememberedOnlineLogin> {
    online_workspace::remembered_login(base_url)
}

#[tauri::command]
fn logout_online_service() -> Result<online_workspace::OnlineServiceSettings, String> {
    online_workspace::sign_out()
}

/// Makes a transactionally consistent SQLite backup of the workspace currently
/// open in Taskitty. Copying its database file directly is unsafe when SQLite
/// is using a WAL, so shared-workspace upload always uses SQLite's backup API.
fn snapshot_from_connection(source: &Connection) -> Result<Vec<u8>, String> {
    let source = source.as_sqlite().ok_or("a PostgreSQL workspace cannot be published as a shared snapshot")?;
    let temporary = workspace::data_dir().join(format!(
        ".online-snapshot-{}-{}.sqlite",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default(),
    ));
    let result: Result<(), rusqlite::Error> = (|| {
        let mut destination = rusqlite::Connection::open(&temporary)?;
        let backup = rusqlite::backup::Backup::new(source, &mut destination)?;
        backup.run_to_completion(64, std::time::Duration::from_millis(5), None)?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("could not create a consistent workspace snapshot: {error}"));
    }
    let bytes = std::fs::read(&temporary)
        .map_err(|error| format!("could not read workspace snapshot: {error}"));
    let _ = std::fs::remove_file(&temporary);
    bytes
}

/// Moves the embedded attachment BLOBs of a snapshot into content-addressed
/// objects for upload, returning the compacted snapshot and those objects.
fn externalize_snapshot_attachments(snapshot: Vec<u8>) -> Result<(Vec<u8>, Vec<(String, Vec<u8>)>), String> {
    let temporary = workspace::data_dir().join(format!(
        ".online-externalize-{}-{}.sqlite",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default(),
    ));
    std::fs::write(&temporary, &snapshot).map_err(|error| format!("could not prepare attachments for upload: {error}"))?;
    let result: Result<Vec<(String, Vec<u8>)>, rusqlite::Error> = (|| {
        let mut connection = Connection::open(&temporary)?;
        let objects = crate::attachment_store::externalize_embedded_blobs(&mut connection)?;
        if !objects.is_empty() {
            connection.execute_batch("VACUUM")?;
        }
        Ok(objects)
    })();
    let outcome = match result {
        Ok(objects) if objects.is_empty() => Ok((snapshot, objects)),
        Ok(objects) => std::fs::read(&temporary)
            .map(|bytes| (bytes, objects))
            .map_err(|error| format!("could not read the converted workspace snapshot: {error}")),
        Err(error) => Err(format!("could not prepare attachments for upload: {error}")),
    };
    let _ = std::fs::remove_file(&temporary);
    outcome
}

/// Converts the active online cache's embedded BLOBs into managed objects
/// before a push, so they are published to S3 like every newer attachment.
/// A consistent backup of the cache is written first; caches without BLOBs
/// are untouched.
fn externalize_cache_attachments(state: &State<'_, AppState>) -> Result<(), String> {
    let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
    let cache = db.path.clone();
    db.with_conn(|connection| -> Result<(), String> {
        let pending: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM attachment WHERE file IS NOT NULL AND length(file)>0 AND length(file)<=?",
                [crate::attachment_store::MAX_SHARED_OBJECT_BYTES as i64],
                |row| row.get(0),
            )
            .map_err(|error| format!("could not inspect cached attachments: {error}"))?;
        if pending == 0 {
            return Ok(());
        }
        let backup = cache.with_extension(format!(
            "sqlite.before-attachment-migration-{}",
            chrono::Utc::now().format("%Y%m%d-%H%M%S")
        ));
        std::fs::write(&backup, snapshot_from_connection(connection)?)
            .map_err(|error| format!("could not back up the online cache before converting attachments: {error}"))?;
        crate::attachment_store::migrate_embedded_blobs_for_sharing(connection)
            .map_err(|error| format!("could not convert cached attachments; backup is at {}: {error}", backup.display()))?;
        // Compaction only shrinks the next snapshot; another open connection
        // can make it busy, which must not block publishing.
        if let Err(error) = connection.execute_batch("VACUUM") {
            eprintln!("taskitty: online cache not compacted after attachment conversion: {error}");
        }
        Ok(())
    })
}

fn active_workspace_snapshot(state: &State<'_, AppState>) -> Result<Vec<u8>, String> {
    let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
    let mut snapshot = None;
    db.with_conn(|source| {
        snapshot = Some(snapshot_from_connection(source));
        Ok::<(), rusqlite::Error>(())
    }).map_err(|error| format!("could not create a consistent workspace snapshot: {error}"))?;
    snapshot.expect("workspace snapshot closure always runs")
}

/// Takes a safe SQLite backup from a registered *local* workspace. The chosen
/// source can be inactive, avoiding a surprising workspace switch merely to
/// publish it online.
fn local_workspace_snapshot(path: &str, allow_deleted_online_cache: bool, state: &State<'_, AppState>) -> Result<Vec<u8>, String> {
    let source = std::path::PathBuf::from(path.trim());
    let registry = workspace::Registry::load(&workspace::registry_file());
    if !registry.workspaces.iter().any(|candidate| workspace::same_path_str(candidate, &source.to_string_lossy())) {
        return Err("select a registered local workspace".into());
    }
    if workspace::is_online_cache_path(&source) && !allow_deleted_online_cache {
        return Err("an online cache cannot be used to create another online workspace".into());
    }
    workspace::validate_taskitty_db(&source)?;
    let is_active = {
        let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
        workspace::same_path_str(&db.path.to_string_lossy(), &source.to_string_lossy())
    };
    if is_active { return active_workspace_snapshot(state); }
    let connection = Connection::open(&source)
        .map_err(|error| format!("could not open selected local workspace: {error}"))?;
    snapshot_from_connection(&connection)
}

/// Creates an online workspace from the active local workspace, then switches
/// to the newly created online cache. No existing local file is deleted.
#[tauri::command]
async fn create_online_workspace(
    name: String,
    source_workspace_path: String,
    state: State<'_, AppState>,
) -> Result<workspace::WorkspaceEntry, String> {
    let source = std::path::Path::new(source_workspace_path.trim());
    let allow_deleted_online_cache = if workspace::is_online_cache_path(source) {
        let Some(id) = source.file_stem().and_then(|stem| stem.to_str()) else {
            return Err("online cache path has an invalid workspace id".into());
        };
        if online_workspace::list_workspaces().await?.iter().any(|remote| remote.id == id) {
            return Err("an existing online cache cannot be used to create another online workspace".into());
        }
        true
    } else { false };
    let source_managed_objects = if workspace::same_path_str(
        &state.db.lock().unwrap_or_else(|e| e.into_inner()).path.to_string_lossy(),
        &source_workspace_path,
    ) {
        let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
        db.with_conn(|connection| crate::attachment_store::managed_objects(connection))
            .map_err(|error| format!("could not inspect local attachments: {error}"))?
    } else {
        let connection = Connection::open(source)
            .map_err(|error| format!("could not inspect selected local workspace attachments: {error}"))?;
        crate::attachment_store::managed_objects(&connection)
            .map_err(|error| format!("could not inspect local attachments: {error}"))?
    };
    let snapshot = local_workspace_snapshot(&source_workspace_path, allow_deleted_online_cache, &state)?;
    // Embedded BLOBs are published as S3 objects too; only the snapshot copy
    // is rewritten, the local source keeps its attachments exactly as they are.
    let (snapshot, embedded_objects) = externalize_snapshot_attachments(snapshot)?;
    let mut source_managed_objects = source_managed_objects;
    source_managed_objects.extend(embedded_objects);
    source_managed_objects.sort_by(|left, right| left.0.cmp(&right.0));
    source_managed_objects.dedup_by(|left, right| left.0 == right.0);
    let remote = online_workspace::create_workspace(name, snapshot.clone(), &source_managed_objects).await?;
    let cache = online_workspace::replace_cache(&remote.id, remote.revision, &snapshot)?;
    let cache_path = cache.to_string_lossy().into_owned();
    switch_workspace(cache_path.clone(), state.clone())?;
    // The objects live beside the source database; the cache needs its own
    // copies or its covers and attachments would read as missing.
    {
        let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
        db.with_conn(|connection| {
            for (hash, bytes) in &source_managed_objects {
                crate::attachment_store::store_verified(connection, hash, bytes)?;
            }
            Ok::<(), rusqlite::Error>(())
        })
        .map_err(|error| format!("could not copy attachments into the online cache: {error}"))?;
    }
    let registry_file = workspace::registry_file();
    let mut registry = workspace::Registry::load(&registry_file);
    let source_favorite = workspace::is_favorite(&registry, &source_workspace_path);
    let source_group = workspace::group_id_for(&registry, &source_workspace_path);
    let source_project = registry.project_dirs.iter().find(|(path, _)| workspace::same_path_str(path, &source_workspace_path)).map(|(_, dir)| dir.clone());
    workspace::set_display_name(&mut registry, &cache_path, &remote.name)?;
    if source_favorite { workspace::set_favorite(&mut registry, &cache_path, true)?; }
    if let Some(group_id) = source_group { workspace::assign_workspace(&mut registry, &cache_path, Some(group_id))?; }
    workspace::remember_online_source(&mut registry, &remote.id, &source_workspace_path);
    // Conversion makes the cache the one visible workspace. The source database
    // remains untouched on disk and can be registered again deliberately later.
    workspace::suppress_workspace(&mut registry, &source_workspace_path);
    if let Some(project) = source_project { registry.project_dirs.insert(cache_path.clone(), project); }
    registry.active = Some(cache_path.clone());
    registry.save(&registry_file)?;
    let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
    Ok(workspace::entry_for(&registry, &cache_path, &db.path))
}

/// Lists the current user's remote workspaces after authenticating to the
/// configured shared service.
#[tauri::command]
async fn list_online_workspaces() -> Result<Vec<online_workspace::OnlineWorkspace>, String> {
    online_workspace::list_workspaces().await
}

/// Deletes an owner-owned remote workspace without deleting a local SQLite
/// workspace. When this device created the remote copy, its recorded source is
/// restored to the visible registry. Older/unmapped remote workspaces instead
/// keep their local cache visible as a recoverable, recreatable local copy.
#[tauri::command]
async fn delete_online_workspace(workspace_id: String, state: State<'_, AppState>) -> Result<(), String> {
    let cache = online_workspace::cache_path(&workspace_id)?;
    let cache_path = cache.to_string_lossy().into_owned();
    let active = { state.db.lock().unwrap_or_else(|e| e.into_inner()).path.clone() };
    if workspace::same_path_str(&active.to_string_lossy(), &cache_path) {
        return Err("switch to another workspace before deleting this online workspace".into());
    }
    online_workspace::delete_workspace(&workspace_id).await?;

    let registry_file = workspace::registry_file();
    let mut registry = workspace::Registry::load(&registry_file);
    let cache_name = registry
        .display_names
        .iter()
        .find(|(path, _)| workspace::same_path_str(path, &cache_path))
        .map(|(_, name)| name.clone());
    let cache_favorite = workspace::is_favorite(&registry, &cache_path);
    let cache_group = workspace::group_id_for(&registry, &cache_path);
    let cache_project = registry.project_dirs.iter().find(|(path, _)| workspace::same_path_str(path, &cache_path)).map(|(_, dir)| dir.clone());
    let original_source = workspace::take_online_source(&mut registry, &workspace_id);
    let source_is_usable = original_source.as_deref().is_some_and(|source| {
        let path = std::path::Path::new(source);
        path.is_file() && workspace::validate_taskitty_db(path).is_ok()
    });

    if let Some(source) = original_source.filter(|_| source_is_usable) {
        if !registry
            .workspaces
            .iter()
            .any(|known| workspace::same_path_str(known, &source))
        {
            registry.workspaces.push(source.clone());
        }
        workspace::unsuppress_workspace(&mut registry, &source);
        if let Some(name) = cache_name {
            workspace::set_display_name(&mut registry, &source, &name)?;
        }
        if cache_favorite {
            workspace::set_favorite(&mut registry, &source, true)?;
        }
        if let Some(group_id) = cache_group {
            workspace::assign_workspace(&mut registry, &source, Some(group_id))?;
        }
        // The original source is now the visible local workspace; retain the
        // cache only as an on-disk recovery backup, never delete either file.
        workspace::suppress_workspace(&mut registry, &cache_path);
        if let Some(project) = cache_project { registry.project_dirs.insert(source.clone(), project); }
    } else {
        // Older clients did not persist source metadata. Do not guess which
        // suppressed file belonged to this remote workspace; expose the cache
        // as a local recovery copy instead of hiding the user's only known copy.
        workspace::unsuppress_workspace(&mut registry, &cache_path);
        if !registry
            .workspaces
            .iter()
            .any(|known| workspace::same_path_str(known, &cache_path))
        {
            registry.workspaces.push(cache_path);
        }
    }
    registry.save(&registry_file)
}

/// Turns a managed-cache database into a normal named local workspace. This is
/// deliberately a local-only copy-and-promote operation: it never contacts the
/// shared service or infers authority from the cache directory's legacy name.
/// It takes a SQLite backup, retains the cache as a suppressed recovery copy,
/// and never overwrites another local database.
#[tauri::command]
fn promote_online_cache_to_local(
    workspace_id: String,
    local_name: String,
    archive_existing: bool,
    state: State<'_, AppState>,
) -> Result<workspace::WorkspaceEntry, String> {
    let id = workspace_id.trim();
    if id.is_empty() { return Err("missing online workspace id".into()); }

    let display_name = local_name.trim();
    if display_name.is_empty() { return Err("enter a local workspace name".into()); }
    let clean_name = workspace::sanitize_workspace_name(display_name);
    let destination = workspace::data_dir().join(format!("{clean_name}.sqlite"));
    if destination.exists() && !archive_existing {
        return Err(format!("{} already exists; choose a different local workspace name", destination.display()));
    }
    let cache = online_workspace::cache_path(id)?;
    workspace::validate_taskitty_db(&cache)?;
    let cache_path = cache.to_string_lossy().into_owned();

    let snapshot = {
        let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
        if workspace::same_path_str(&db.path.to_string_lossy(), &cache_path) {
            let mut snapshot = None;
            db.with_conn(|source| {
                snapshot = Some(snapshot_from_connection(source));
                Ok::<(), rusqlite::Error>(())
            }).map_err(|error| format!("could not create a consistent workspace snapshot: {error}"))?;
            snapshot.expect("workspace snapshot closure always runs")?
        } else {
            let source = Connection::open(&cache)
                .map_err(|error| format!("could not open managed cache: {error}"))?;
            snapshot_from_connection(&source)?
        }
    };
    let pending = destination.with_extension(format!("sqlite.promoting-{}", std::process::id()));
    std::fs::write(&pending, snapshot)
        .map_err(|error| format!("could not write local workspace copy: {error}"))?;
    if destination.exists() {
        let active = { state.db.lock().unwrap_or_else(|e| e.into_inner()).path.clone() };
        if workspace::same_path_str(&active.to_string_lossy(), &destination.to_string_lossy()) {
            let _ = std::fs::remove_file(&pending);
            return Err("switch away from the existing local workspace before archiving it".into());
        }
        let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
        let archive = destination.with_extension(format!("before-local-promotion-{stamp}.sqlite"));
        if let Err(error) = std::fs::rename(&destination, &archive) {
            let _ = std::fs::remove_file(&pending);
            return Err(format!("could not archive existing local workspace: {error}"));
        }
    }
    if let Err(error) = std::fs::rename(&pending, &destination) {
        let _ = std::fs::remove_file(&pending);
        return Err(format!("could not finalize local workspace copy: {error}"));
    }

    let destination_path = destination.to_string_lossy().into_owned();
    let mut db = state.db.lock().unwrap_or_else(|e| e.into_inner());
    let cache_is_active = workspace::same_path_str(&db.path.to_string_lossy(), &cache_path);
    let replacement = if cache_is_active {
        Some(AppDb::open(&destination).map_err(|error| format!("could not open promoted local workspace: {error}"))?)
    } else { None };
    let registry_file = workspace::registry_file();
    let mut registry = workspace::Registry::load(&registry_file);
    workspace::promote_online_cache_to_local(&mut registry, &cache_path, &destination_path, display_name)?;
    registry.online_sources.remove(id);
    if cache_is_active { registry.active = Some(destination_path.clone()); }
    registry.save(&registry_file)?;
    if let Some(replacement) = replacement { *db = replacement; }
    Ok(workspace::entry_for(&registry, &destination_path, &db.path))
}

/// Downloads the chosen online workspace into Taskitty's per-user cache,
/// validates it as a Unity-compatible Taskitty SQLite database, preserves a
/// dated cache backup, then opens the cache as the active workspace.
#[tauri::command]
async fn open_online_workspace(
    workspace_id: String,
    state: State<'_, AppState>,
) -> Result<workspace::WorkspaceEntry, String> {
    let (remote, snapshot) = online_workspace::download_workspace(&workspace_id).await?;
    let cache = online_workspace::cache_path(&remote.id)?;
    {
        let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
        if workspace::same_path_str(&db.path.to_string_lossy(), &cache.to_string_lossy()) {
            return Err("this online workspace is already open; sync controls will be added before replacing its active cache".into());
        }
    }
    let cache = online_workspace::replace_cache(&remote.id, remote.revision, &snapshot)?;
    let cache_path = cache.to_string_lossy().into_owned();
    switch_workspace(cache_path.clone(), state.clone())?;
    hydrate_online_assets_best_effort(&remote.id, &state).await;
    let registry_file = workspace::registry_file();
    let mut registry = workspace::Registry::load(&registry_file);
    workspace::set_display_name(&mut registry, &cache_path, &remote.name)?;
    registry.save(&registry_file)?;
    let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
    Ok(workspace::entry_for(&registry, &cache_path, &db.path))
}

/// Downloads the managed attachment objects the active online cache references
/// but does not hold locally. Each object is fetched by digest and verified
/// before it is written; the database lock is never held across a request.
async fn hydrate_online_assets(workspace_id: &str, state: &State<'_, AppState>) -> Result<usize, String> {
    let cache = online_workspace::cache_path(workspace_id)?;
    let missing = {
        let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
        if !workspace::same_path_str(&db.path.to_string_lossy(), &cache.to_string_lossy()) {
            return Ok(0);
        }
        db.with_conn(|connection| crate::attachment_store::missing_managed_hashes(connection))
            .map_err(|error| format!("could not inspect cached attachments: {error}"))?
    };
    let mut stored = 0;
    for hash in missing {
        let bytes = online_workspace::download_asset(workspace_id, &hash).await?;
        let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
        if !workspace::same_path_str(&db.path.to_string_lossy(), &cache.to_string_lossy()) {
            break;
        }
        db.with_conn(|connection| crate::attachment_store::store_verified(connection, &hash, &bytes))
            .map_err(|error| format!("could not cache a downloaded attachment: {error}"))?;
        stored += 1;
    }
    Ok(stored)
}

/// Opening or syncing must not fail just because an attachment could not be
/// fetched right now; the next open, pull or sync retries the missing ones.
async fn hydrate_online_assets_best_effort(workspace_id: &str, state: &State<'_, AppState>) {
    if let Err(error) = hydrate_online_assets(workspace_id, state).await {
        eprintln!("taskitty: online attachments not fully downloaded: {error}");
    }
}

/// Pushes the active online cache against the revision at which that cache was
/// downloaded. A concurrent remote edit yields the service's 409 conflict
/// error rather than overwriting data silently.
async fn publish_active_online_workspace(
    workspace_id: &str,
    state: &State<'_, AppState>,
) -> Result<online_workspace::OnlineWorkspace, String> {
    let cache = online_workspace::cache_path(workspace_id)?;
    {
        let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
        if !workspace::same_path_str(&db.path.to_string_lossy(), &cache.to_string_lossy()) {
            return Err("open this online workspace before pushing its cache".into());
        }
    }
    // A failed conversion leaves the BLOBs embedded, which still publishes
    // correctly; it is retried on the next push.
    if let Err(error) = externalize_cache_attachments(state) {
        eprintln!("taskitty: {error}");
    }
    let managed_objects = {
        let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
        db.with_conn(|connection| crate::attachment_store::managed_objects(connection))
            .map_err(|error| format!("could not read managed attachments before push: {error}"))?
    };
    let snapshot = active_workspace_snapshot(state)?;
    let expected_revision = online_workspace::cached_revision(workspace_id)?;
    // Publish attachment objects before the snapshot. A snapshot that names an
    // absent object is rejected by the service, and the objects remain harmless
    // if the revision-fenced snapshot publish later conflicts.
    online_workspace::upload_missing_assets(workspace_id, managed_objects).await?;
    let remote = online_workspace::push_workspace(workspace_id, expected_revision, snapshot.clone()).await?;
    online_workspace::save_cached_revision(workspace_id, remote.revision, &snapshot)?;
    Ok(remote)
}

#[tauri::command]
async fn push_online_workspace(
    workspace_id: String,
    state: State<'_, AppState>,
) -> Result<online_workspace::OnlineWorkspace, String> {
    publish_active_online_workspace(&workspace_id, &state).await
}

/// Fetches the remote revision only. It never downloads or writes a snapshot,
/// so people can inspect whether a pull is needed without risking local work.
#[tauri::command]
async fn fetch_online_workspace(
    workspace_id: String,
    state: State<'_, AppState>,
) -> Result<online_workspace::OnlineWorkspaceFetch, String> {
    let cache = online_workspace::cache_path(&workspace_id)?;
    let active = { state.db.lock().unwrap_or_else(|e| e.into_inner()).path.clone() };
    if !workspace::same_path_str(&active.to_string_lossy(), &cache.to_string_lossy()) {
        return Err("open this online workspace before fetching changes".into());
    }
    online_workspace::fetch_workspace(&workspace_id).await
}

/// Downloads and activates a newer remote snapshot only when this cache is
/// unchanged since its last download/push. A changed local cache is a real
/// conflict: replacing it would silently lose desktop work, so the user must
/// push or resolve that situation first.
#[tauri::command]
async fn pull_online_workspace(
    workspace_id: String,
    state: State<'_, AppState>,
) -> Result<online_workspace::OnlineWorkspace, String> {
    let cache = online_workspace::cache_path(&workspace_id)?;
    let active = { state.db.lock().unwrap_or_else(|e| e.into_inner()).path.clone() };
    if !workspace::same_path_str(&active.to_string_lossy(), &cache.to_string_lossy()) {
        return Err("open this online workspace before pulling changes".into());
    }
    let fetched = online_workspace::fetch_workspace(&workspace_id).await?;
    if !fetched.remote_changed {
        return Ok(fetched.workspace);
    }
    let (remote, snapshot) = online_workspace::download_workspace(&workspace_id).await?;
    // Check after the network awaits, so an edit made while downloading is
    // still protected rather than being overwritten by the replacement.
    let local = active_workspace_snapshot(&state)?;
    if !online_workspace::cache_matches_snapshot(&workspace_id, &local)? {
        return Err("pull stopped: this desktop cache has local changes and the remote workspace also changed. Push your changes first, or resolve the conflict without overwriting either copy.".into());
    }

    // Windows cannot replace a SQLite file while the active connection holds
    // it open. Detach in-memory state first, then replace the cache and reopen
    // it through the normal switching path. The old file is backed up by
    // replace_cache and was proven unchanged above.
    {
        let mut db = state.db.lock().unwrap_or_else(|e| e.into_inner());
        if !workspace::same_path_str(&db.path.to_string_lossy(), &cache.to_string_lossy()) {
            return Err("the active workspace changed while pulling; no files were replaced".into());
        }
        *db = AppDb::open(&workspace::default_db_path())
            .map_err(|error| format!("could not prepare the remote workspace pull: {error}"))?;
    }
    let cache = online_workspace::replace_cache(&remote.id, remote.revision, &snapshot)?;
    let cache_path = cache.to_string_lossy().into_owned();
    switch_workspace(cache_path.clone(), state.clone())?;
    hydrate_online_assets_best_effort(&remote.id, &state).await;
    let registry_file = workspace::registry_file();
    let mut registry = workspace::Registry::load(&registry_file);
    workspace::set_display_name(&mut registry, &cache_path, &remote.name)?;
    registry.save(&registry_file)?;
    Ok(remote)
}

/// Uploads only when the active database is one of Taskitty's online caches.
/// Local workspaces intentionally return a distinct no-op result: callers can
/// run this after ordinary edits without making local-only work depend on the
/// shared service being available.
#[tauri::command]
async fn sync_active_online_workspace(
    state: State<'_, AppState>,
) -> Result<Option<online_workspace::OnlineWorkspace>, String> {
    let active_path = {
        let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
        db.path.clone()
    };
    let Some(id) = active_path.file_stem().and_then(|stem| stem.to_str()).map(str::to_string) else {
        return Ok(None);
    };
    let Ok(cache) = online_workspace::cache_path(&id) else { return Ok(None); };
    if !workspace::same_path_str(&active_path.to_string_lossy(), &cache.to_string_lossy()) {
        return Ok(None);
    }
    // Also heals caches created before attachments were copied into them.
    hydrate_online_assets_best_effort(&id, &state).await;
    Ok(Some(publish_active_online_workspace(&id, &state).await?))
}

/// Removes a workspace from the list (the file itself is never deleted). The
/// default database cannot be removed; removing the active one falls back to it.
#[tauri::command]
fn forget_workspace(path: String, state: State<'_, AppState>) -> Result<(), String> {
    let path_str = path.trim().to_string();
    let default_path = workspace::default_db_path();
    if workspace::same_path_str(&path_str, &default_path.to_string_lossy()) {
        return Err("the default workspace cannot be removed".into());
    }

    let mut db_guard = state.db.lock().unwrap_or_else(|e| e.into_inner());
    // If it is the active database, switch back to the default first.
    if workspace::same_path_str(&db_guard.path.to_string_lossy(), &path_str) {
        *db_guard = AppDb::open(&default_path).map_err(|e| format!("cannot open {}: {e}", default_path.display()))?;
    }

    let reg_file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&reg_file);
    workspace::unregister_workspace(&mut reg, &path_str);
    if sql::is_postgres_url(&path_str) {
        pg_workspace::forget_password(&path_str);
    }
    if reg.active.as_deref().map(|a| workspace::same_path_str(a, &path_str)) == Some(true) {
        reg.active = Some(default_path.to_string_lossy().into_owned());
    }
    reg.save(&reg_file)?;
    Ok(())
}

/// Lists the named workspace groups in registry order.
#[tauri::command]
fn list_workspace_groups() -> Vec<workspace::WorkspaceGroup> {
    let reg = workspace::Registry::load(&workspace::registry_file());
    reg.groups
}

/// Creates a named group for categorizing workspaces. `parent_id` is the id of
/// the parent folder (`None` = top-level). Old callers that omit it get a
/// top-level group.
#[tauri::command]
fn create_workspace_group(name: String, parent_id: Option<i64>) -> Result<workspace::WorkspaceGroup, String> {
    let file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&file);
    let group = workspace::create_group(&mut reg, &name, parent_id)?;
    reg.save(&file)?;
    Ok(group)
}

/// Moves a group to a new parent folder (`parent_id` null = top-level). The
/// group's workspaces keep their assignment. Rejects moving a group under
/// itself or one of its subfolders.
#[tauri::command]
fn move_workspace_group(id: i64, parent_id: Option<i64>) -> Result<workspace::WorkspaceGroup, String> {
    let file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&file);
    let group = workspace::move_group(&mut reg, id, parent_id)?;
    reg.save(&file)?;
    Ok(group)
}

/// Renames a group (its workspaces keep their assignment).
#[tauri::command]
fn rename_workspace_group(id: i64, name: String) -> Result<workspace::WorkspaceGroup, String> {
    let file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&file);
    let group = workspace::rename_group(&mut reg, id, &name)?;
    reg.save(&file)?;
    Ok(group)
}

/// Updates a group's optional display style (icon + color) shown on its sidebar
/// head. Each argument is tri-state: absent leaves that field untouched, an
/// empty string clears it, anything else sets it. The icon is free-form short
/// text (emoji or symbol); the color must be `#rrggbb`.
#[tauri::command]
fn set_workspace_group_style(id: i64, icon: Option<String>, color: Option<String>) -> Result<workspace::WorkspaceGroup, String> {
    let file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&file);
    let group = workspace::set_group_style(&mut reg, id, icon.as_deref(), color.as_deref())?;
    reg.save(&file)?;
    Ok(group)
}

/// Deletes a group; its workspaces become ungrouped but stay registered.
#[tauri::command]
fn delete_workspace_group(id: i64) -> Result<(), String> {
    let file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&file);
    workspace::delete_group(&mut reg, id)?;
    reg.save(&file)?;
    Ok(())
}

/// Moves a registered workspace into a group (`groupId` null = ungrouped).
#[tauri::command]
fn assign_workspace_to_group(path: String, group_id: Option<i64>) -> Result<(), String> {
    let file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&file);
    workspace::assign_workspace(&mut reg, &path, group_id)?;
    reg.save(&file)?;
    Ok(())
}

/// Toggles the favorite (star/pin) flag of a registered workspace and returns its
/// updated entry. Favorited workspaces are pinned at the top of the lists.
#[tauri::command]
fn toggle_workspace_favorite(path: String, state: State<'_, AppState>) -> Result<workspace::WorkspaceEntry, String> {
    // Hold the database handle like `add_workspace` so concurrent registry edits serialize.
    let db_guard = state.db.lock().unwrap_or_else(|e| e.into_inner());
    let reg_file = workspace::registry_file();
    let mut reg = workspace::Registry::load(&reg_file);
    workspace::toggle_favorite(&mut reg, &path)?;
    reg.save(&reg_file)?;
    let key = workspace::canonical_path(&reg, &path).ok_or_else(|| "workspace is not registered".to_string())?;
    Ok(workspace::entry_for(&reg, &key, &db_guard.path))
}

/// Creates one workspace per immediate subfolder of `dir_path` (each becomes a
/// `<name>.sqlite` database in the Taskitty data folder) and registers them,
/// optionally into an existing group (`groupId` wins over `groupAlias`).
/// Existing workspaces are skipped so rerunning on the same folder never
/// duplicates; returns one outcome per subfolder for the UI to display.
#[tauri::command]
fn create_workspaces_from_dir(
    dir_path: String,
    group_id: Option<i64>,
    group_alias: Option<String>,
) -> Result<Vec<workspace::BatchOutcome>, String> {
    workspace::create_workspaces_from_dir(&std::path::PathBuf::from(dir_path), group_id, group_alias.as_deref())
}

/// Writes an opt-in project-local configuration for one registered workspace.
/// When `author_id` is supplied (with the member's name) it records who records
/// work for the project, so CLI-created tasks/comments are attributed to them.
#[tauri::command]
fn write_project_config(
    dir_path: String,
    workspace_path: String,
    replace: bool,
    author_id: Option<i64>,
    author_name: Option<String>,
) -> Result<String, String> {
    workspace::write_project_config(
        &dir_path,
        &workspace_path,
        replace,
        author_id,
        author_name.as_deref(),
    )
}

// ---------------------------------------------------------------------------
// Local automation API management (settings overlay)
//
// Released users have no terminal, so the app itself manages the standalone
// `taskitty-api` server: it locates the binary beside its own executable (dev
// builds and portable folders ship both side by side; installers use Tauri's
// externalBin), spawns it detached so the server survives app exit, and tracks
// liveness through the loopback port. PID/log files live in `workspace::data_dir()` —
// the same paths .agents/skills/taskitty/scripts/taskitty-launcher.cjs uses, so both management surfaces
// interoperate (a server started by either is visible to the other).
// ---------------------------------------------------------------------------

/// Snapshot of the local API server for the settings UI.
#[derive(Clone, serde::Serialize)]
pub struct ApiStatus {
    pub running: bool,
    /// `http://127.0.0.1:<port>` at which the app starts/queries the server.
    pub url: String,
    /// PID from our pid file; None when unknown (e.g., started externally).
    pub pid: Option<u32>,
}

fn api_port_open(port: u16) -> bool {
    let addr = std::net::SocketAddr::new(std::net::IpAddr::from([127, 0, 0, 1]), port);
    std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(400)).is_ok()
}

fn api_read_pid_file(path: &std::path::Path) -> Option<u32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Port state is the source of truth; a pid file with no listener is stale and
/// gets cleaned up (this also recovers from externally started servers dying).
fn api_process_status(port: u16, pid_file: &std::path::Path) -> ApiStatus {
    let running = api_port_open(port);
    let pid = if running {
        api_read_pid_file(pid_file)
    } else {
        let _ = std::fs::remove_file(pid_file); // best-effort stale cleanup
        None
    };
    ApiStatus { running, url: format!("http://127.0.0.1:{port}"), pid }
}

/// Best-effort kill of a PID we started; a "no such process" outcome is fine —
/// callers re-check the port and escalate (Unix) if it is still listening. A
/// recycled PID would be killed too: the same accepted assumption as
/// .agents/skills/taskitty/scripts/taskitty-launcher.cjs makes with its pid file.
#[cfg(windows)]
fn api_kill_pid(pid: u32) {
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(std::process::Stdio::null())
        .status();
}

#[cfg(not(windows))]
fn api_kill_pid(pid: u32, force: bool) {
    let signal = if force { "-9" } else { "-TERM" };
    let _ = std::process::Command::new("kill")
        .args([signal, &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .status();
}

/// Spawns the server detached (no console window on Windows) and waits until
/// its port accepts connections. Idempotent: an already-listening port — even
/// one owned by a server started outside Taskitty — is returned as-is.
fn api_process_start(exe: &std::path::Path, port: u16, pid_file: &std::path::Path, log_file: &std::path::Path) -> Result<ApiStatus, String> {
    if api_port_open(port) {
        return Ok(api_process_status(port, pid_file));
    }

    for dir in [pid_file.parent(), log_file.parent()]
        .into_iter()
        .flatten()
        .filter(|p| !p.as_os_str().is_empty())
    {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let log = std::fs::OpenOptions::new().create(true).append(true).open(log_file)
        .map_err(|e| format!("cannot open API server log {}: {e}", log_file.display()))?;

    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--port").arg(port.to_string()).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const DETACHED_PROCESS: u32 = 0x0000_0008; // survives app exit, own process group
        const CREATE_NO_WINDOW: u32 = 0x0800_0000; // no console flash for console-subsystem builds
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW);
    }

    let stdout_log = log.try_clone().map_err(|e| format!("cannot open API server log: {e}"))?;
    let child = cmd.stdout(stdout_log).stderr(log).spawn()
        .map_err(|e| format!("failed to start {}: {e}", exe.display()))?;
    let _ = std::fs::write(pid_file, child.id().to_string()); // best effort: status still works through the port

    // The server binds in milliseconds (no build step at runtime); the budget is for slow disks.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !api_port_open(port) {
        if std::time::Instant::now() > deadline {
            let _ = std::fs::remove_file(pid_file);
            return Err(format!(
                "the API server did not open port {port} within 30s — check {} for the reason",
                log_file.display()
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Ok(api_process_status(port, pid_file))
}

/// Stops a server Taskitty started itself. A running port with no usable pid
/// file means it was started elsewhere (launcher / cargo run) — say so instead
/// of guessing at PIDs we do not own.
fn api_process_stop(port: u16, pid_file: &std::path::Path) -> Result<ApiStatus, String> {
    if !api_port_open(port) {
        return Ok(api_process_status(port, pid_file)); // status() also clears the stale file
    }

    let Some(pid) = api_read_pid_file(pid_file) else {
        return Err(format!(
            "the API is running on port {port}, but Taskitty does not hold its PID — it was started outside the app (for example via `npm run taskitty:start-api`). Stop it with that tool or by ending the process."
        ));
    };

    #[cfg(windows)]
    {
        api_kill_pid(pid); // immediate: /T kills the whole tree with /F
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        while api_port_open(port) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }
    #[cfg(not(windows))]
    {
        api_kill_pid(pid, false); // SIGTERM first: graceful shutdown
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        while api_port_open(port) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        if api_port_open(port) {
            api_kill_pid(pid, true); // escalate to SIGKILL
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
            while api_port_open(port) && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        }
    }

    if api_port_open(port) {
        return Err(format!("could not stop the API server (PID {pid}); it is still listening on port {port}"));
    }
    let _ = std::fs::remove_file(pid_file);
    Ok(api_process_status(port, pid_file))
}

/// Locates `taskitty-api` for spawning, in order of preference: beside the app
/// executable (dev builds and portable folders ship both side by side), then one
/// level up from there — cargo copies build artifacts into `target/<profile>/deps`,
/// so an app launched from that folder still finds the sidecar in the real output
/// dir — and finally the Tauri bundle resource dir (externalBin installers).
fn api_exe_path(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    const NAME: &str = if cfg!(windows) { "taskitty-api.exe" } else { "taskitty-api" };
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(NAME));
            if let Some(up) = dir.parent() {
                let up_candidate = up.join(NAME);
                if !candidates.contains(&up_candidate) {
                    candidates.push(up_candidate);
                }
            }
        }
    }
    if let Ok(res) = app.path().resource_dir() {
        let res_candidate = res.join(NAME);
        if !candidates.contains(&res_candidate) {
            candidates.push(res_candidate);
        }
    }
    for candidate in &candidates {
        if candidate.is_file() {
            return Ok(candidate.clone());
        }
    }
    Err(format!(
        "could not find the taskitty-api executable (looked at: {}). It ships next to the app binary — build with `npm run build` and start target/release/taskitty.exe; an app launched from cargo's deps folder should be started from its parent directory instead.",
        candidates.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(" | ")
    ))
}

/// Current state of the local API server for the settings overlay.
#[tauri::command]
fn api_status() -> ApiStatus {
    let pid_file = workspace::data_dir().join("api.pid");
    api_process_status(crate::api::default_port(), &pid_file)
}

/// Starts the bundled server (idempotent — an already-running server is left
/// untouched). Returns the resulting status.
#[tauri::command]
fn api_start(app: AppHandle) -> Result<ApiStatus, String> {
    let port = crate::api::default_port();
    if api_port_open(port) {
        return Ok(api_process_status(port, &workspace::data_dir().join("api.pid")));
    }
    let exe = api_exe_path(&app)?;
    let data = workspace::data_dir();
    // Make the release sidecar discoverable to the shipped npm/PowerShell
    // helpers after the desktop app has found it. A child process cannot set a
    // persistent environment variable for the user's shell, so this per-user
    // file is the durable equivalent of TASKITTY_API_EXE.
    std::fs::write(data.join("api-server-path"), format!("{}\n", exe.display()))
        .map_err(|error| format!("could not record Taskitty API executable path: {error}"))?;
    api_process_start(&exe, port, &data.join("api.pid"), &data.join("api-server.log"))
}

/// Stops the server Taskitty started itself (see `api_process_stop`).
#[tauri::command]
fn api_stop() -> Result<ApiStatus, String> {
    api_process_stop(crate::api::default_port(), &workspace::data_dir().join("api.pid"))
}

/// The persisted bearer token (generated on first use) for the settings UI.
#[tauri::command]
fn api_token() -> Result<String, String> {
    crate::api::managed_token()
}

async fn worker_request(path: &str, body: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    if !api_port_open(crate::api::default_port()) { return Err("Start the local Automation API server first.".into()); }
    let token = crate::api::managed_token()?;
    let url = format!("http://127.0.0.1:{}{path}", crate::api::default_port());
    let client = reqwest::Client::new();
    let request = match body { Some(value) => client.post(url).json(&value), None => client.get(url) };
    let response = request.bearer_auth(token).send().await.map_err(|e| e.to_string())?;
    let code = response.status();
    let value: serde_json::Value = response.json().await.map_err(|e| e.to_string())?;
    if !code.is_success() { return Err(value.get("error").and_then(|v| v.as_str()).unwrap_or("Worker request failed").to_string()); }
    Ok(value)
}

#[tauri::command]
async fn automation_worker_get() -> Result<serde_json::Value, String> { worker_request("/v1/automation/worker", None).await }
#[tauri::command]
async fn automation_worker_save(config: automation_worker::WorkerConfig) -> Result<serde_json::Value, String> {
    worker_request("/v1/automation/worker", Some(serde_json::to_value(config).map_err(|e| e.to_string())?)).await
}
#[tauri::command]
async fn automation_worker_run(task_id: Option<i64>, workspace: String, prompt: Option<String>) -> Result<serde_json::Value, String> {
    worker_request("/v1/automation/worker/run", Some(serde_json::json!({"task_id": task_id, "workspace": workspace, "prompt": prompt}))).await
}

// ---------------------------------------------------------------------------
// Android companion pairing + offline sync settings (task 194)
//
// The opt-in LAN endpoint is off by default; these commands manage the persisted
// config, the one-time pairing code and the paired-device registry. Device tokens
// are deliberately never returned to the desktop UI — they appear once, on the
// phone's pairing page.
// ---------------------------------------------------------------------------

/// Sanitized view of a paired device for the settings overlay (no token).
#[derive(Clone, serde::Serialize)]
pub struct CompanionDeviceView {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub last_seen_at: Option<String>,
}

/// Snapshot of the opt-in companion endpoint for the settings overlay (task 194).
#[derive(Clone, serde::Serialize)]
pub struct CompanionStatus {
    pub enabled: bool,
    /// Active transport: `"lan"` (plain HTTP) or `"tls"` (self-signed certificate).
    pub mode: String,
    pub bind_address: String,
    pub port: u16,
    /// URL phones connect to once the endpoint is enabled and the server runs.
    pub url: String,
    /// SHA-256 leaf-certificate fingerprint in TLS mode. Android pins this
    /// certificate per companion instead of trusting every user-installed CA.
    pub tls_fingerprint: Option<String>,
    /// One-time pairing code currently on offer (display form), if any.
    pub pairing_code: Option<String>,
    /// QR SVG encoding the pairing URL; present while a code is on offer.
    pub qr_svg: Option<String>,
    pub devices: Vec<CompanionDeviceView>,
}

fn companion_store() -> crate::api::CompanionStore {
    crate::api::CompanionStore::new(crate::api::CompanionStore::default_path())
}

/// The URL phones will use to reach the companion listener. A wildcard bind is
/// advertised through the machine's primary LAN address instead of `0.0.0.0`;
/// `scheme` selects http (LAN mode) or https (TLS mode).
fn companion_endpoint_url(scheme: &str, bind_address: &str, port: u16) -> String {
    let host = if bind_address.is_empty() || bind_address == "0.0.0.0" || bind_address == "::" {
        crate::api::primary_lan_ipv4().unwrap_or_else(|| "127.0.0.1".to_string())
    } else {
        bind_address.to_string()
    };
    format!("{scheme}://{host}:{port}")
}

/// `a1b2c3d4` → `A1B2-C3D4` for display; short/odd codes pass through.
fn display_pairing_code(raw: &str) -> String {
    let raw = raw.replace('-', "");
    if raw.len() >= 8 && raw.len() % 2 == 0 {
        format!("{}-{}", &raw[..4], &raw[4..]).to_uppercase()
    } else {
        raw.to_uppercase()
    }
}

fn companion_status_inner() -> Result<CompanionStatus, String> {
    let config = crate::api::load_companion_config();
    let store = companion_store();
    let code = store.active_pairing_code()?;
    let mode = config.mode().to_string();
    let scheme = if mode == "tls" { "https" } else { "http" };
    let url = companion_endpoint_url(scheme, &config.bind_address, config.port);
    let tls_fingerprint = config.tls().ok().flatten()
        .map(|tls| crate::api::companion_tls_fingerprint(&tls.cert_path))
        .transpose()?;
    let (pairing_code, qr_svg) = match &code {
        Some(raw) => (Some(display_pairing_code(raw)), crate::api::pairing_qr_svg(&url, raw).ok()),
        None => (None, None),
    };
    let devices = store.list_devices()?.into_iter().map(|d| CompanionDeviceView {
        id: d.id, name: d.name, created_at: d.created_at, last_seen_at: d.last_seen_at,
    }).collect();
    Ok(CompanionStatus { enabled: config.enabled, mode, bind_address: config.bind_address, port: config.port, url, tls_fingerprint, pairing_code, qr_svg, devices })
}

/// Current state of the opt-in Android companion endpoint (task 194).
#[tauri::command]
fn companion_status() -> Result<CompanionStatus, String> {
    companion_status_inner()
}

/// Enables or disables the companion listener with the given transport (`"lan"`
/// for plain HTTP, `"tls"` for self-signed TLS) and persists the choice. In TLS
/// mode a self-signed certificate is generated on first enable when none exists.
/// The listener is created when the API server starts, so a server Taskitty
/// started itself is restarted to apply the change immediately; externally
/// started servers keep running until the user restarts them from settings.
#[tauri::command]
fn companion_set_enabled(app: AppHandle, enabled: bool, mode: String) -> Result<CompanionStatus, String> {
    let mode = mode.trim().to_ascii_lowercase();
    if !["lan", "tls"].contains(&mode.as_str()) {
        return Err(format!("unknown companion transport '{mode}' (expected \"lan\" or \"tls\")"));
    }
    let mut config = crate::api::load_companion_config();
    config.enabled = enabled;
    match mode.as_str() {
        "tls" if enabled => {
            // Mint the self-signed pair on first enable; existing files are kept.
            let (cert, key) = crate::api::ensure_companion_tls_cert()?;
            config.tls_cert_path = Some(cert.to_string_lossy().into_owned());
            config.tls_key_path = Some(key.to_string_lossy().into_owned());
        }
        _ => {
            // LAN mode (or disabling): drop the TLS material from the config.
            config.tls_cert_path = None;
            config.tls_key_path = None;
        }
    }
    crate::api::save_companion_config(&config)?;
    let port = crate::api::default_port();
    if api_port_open(port) && api_read_pid_file(&workspace::data_dir().join("api.pid")).is_some() {
        // We own the server: restart it so the listener change applies now.
        let _ = api_process_stop(port, &workspace::data_dir().join("api.pid"));
        let _ = api_start(app);
    }
    companion_status_inner()
}

/// Starts a pairing session: rotates the one-time code and returns it (with QR)
/// so the user can show it to a phone. The code is single-use — pairing or
/// cancelling consumes it.
#[tauri::command]
fn companion_pairing_start() -> Result<CompanionStatus, String> {
    let _code = companion_store().rotate_pairing_code()?;
    companion_status_inner()
}

/// Cancels the pending pairing session; the code stops working immediately.
#[tauri::command]
fn companion_pairing_cancel() -> Result<CompanionStatus, String> {
    companion_store().clear_pairing_code()?;
    companion_status_inner()
}

/// Revokes a paired device by id — its token stops being accepted from the next request on.
#[tauri::command]
fn companion_device_revoke(device_id: String) -> Result<CompanionStatus, String> {
    let _ = companion_store().revoke_device(&device_id)?;
    companion_status_inner()
}

// ---------------------------------------------------------------------------
// Task scripts (task 303). Desktop-only on purpose: the local API exposes no
// way to add, approve or start a script, see task_scripts.rs.
// ---------------------------------------------------------------------------

fn active_workspace_path(state: &State<'_, AppState>) -> String {
    state.db.lock().unwrap_or_else(|e| e.into_inner()).path.to_string_lossy().into_owned()
}

#[tauri::command]
fn task_scripts_list(task_id: i64, state: State<'_, AppState>) -> Result<Vec<task_scripts::JobView>, String> {
    task_scripts::list(&active_workspace_path(&state), task_id)
}

#[tauri::command]
fn task_script_save(job: task_scripts::ScriptJob, state: State<'_, AppState>) -> Result<task_scripts::JobView, String> {
    task_scripts::save(&active_workspace_path(&state), job)
}

#[tauri::command]
fn task_script_delete(id: String, state: State<'_, AppState>) -> Result<(), String> {
    task_scripts::delete(&active_workspace_path(&state), &id)
}

#[tauri::command]
fn task_script_run(id: String, state: State<'_, AppState>) -> Result<task_scripts::JobView, String> {
    task_scripts::start(Some(&active_workspace_path(&state)), &id)
}

// ---------------------------------------------------------------------------
// Application entry
// ---------------------------------------------------------------------------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .setup(|_| {
            // The API process runs the same scheduler; whichever holds its
            // lock fires due scripts, so they also run while the app is closed.
            tauri::async_runtime::spawn(task_scripts::scheduler());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            dbg_log,
            list_boards, workspace_activity_stamp, take_launch_task_id, open_board, board_lists, list_page, task_detail, task_for_comment, export_markdown, create_board, rename_board, save_board_description, save_board_workflow_rules, save_board_auto_assign_tags, save_board_color_cards_by_first_tag, remove_board,
            list_notes, create_note, save_note, remove_note,
            list_mindmap_thoughts, create_mindmap_thought, save_mindmap_thought, remove_mindmap_thought,
            load_connection_graph, list_task_links, add_task_link, remove_task_link, task_mentions,
            load_flow_chart, save_flow_chart, workspace_version, bump_workspace_version, workspace_description, save_workspace_description,
            transcribe_audio, scan_comfyui_instances,
            voice::native_voice_status, voice::install_native_voice_models,
            voice::native_transcription_status, voice::cancel_native_transcription,
            voice::transcribe_audio_native, voice::synthesize_speech_native,
            llm::voice_llm_settings, llm::save_voice_llm_settings,
            llm::clear_voice_llm_api_key, llm::list_voice_llm_models,
            llm::test_voice_llm_provider, llm::interpret_voice_command,
            agent_context::agent_context, agent_context::save_agent_context,
            agent_context::skip_agent_onboarding, agent_context::remember_agent_note,
            blog_credentials::blog_credential_status, blog_credentials::blog_saved_endpoint, blog_credentials::blog_save_endpoint, blog_credentials::load_blog_credentials, blog_credentials::save_blog_credentials, blog_credentials::publish_blog_post, blog_credentials::list_blog_posts,
            add_list, rename_list, remove_list, set_list_hidden, set_list_color, move_all_tasks, minimize_window, start_window_drag, toggle_window_maximized, window_is_maximized, close_window, open_external_url, exports::save_export_file, exports::reveal_export_file,
            add_task, save_task, set_card_date, delete_task, copy_task, copy_list, copy_board, remove_all_checklists, remove_all_tags_from_card, set_task_hidden, toggle_done, toggle_doing, toggle_on_hold, toggle_released, move_task,
            card_attachments, card_cover, add_attachment, remove_attachment, migrate_attachments_to_filesystem, save_attachment_metadata, set_card_cover, task_comment_attachments, add_comment_attachment,
            list_media, upload_media, media_preview, remove_media,
            add_checklist, rename_checklist, remove_checklist,
            add_todo, rename_todo, toggle_todo, remove_todo,
            add_comment, delete_comment, edit_comment, open_comments_window,
            create_tag, save_tag, remove_tag, add_tag_to_card, remove_tag_from_card,
            add_postgres_workspace, copy_workspace_to_postgres,
            list_members, create_member, save_member, remove_member, save_member_avatar,
            add_member_to_card, remove_member_from_card,
            add_member_to_board, remove_member_from_board, get_my_member, set_my_member, get_member_mentions,
            move_list, move_list_to_board, move_board,
            list_milestones, add_milestone_category, rename_milestone_category,
            remove_milestone_category, add_milestone, save_milestone,
            toggle_milestone_done, remove_milestone, import_milestones,
            link_card_to_milestone, unlink_card_from_milestone,
            calendar_tasks, list_all_tags, get_report_tasks, get_outlook_tasks,
            list_workspaces, scan_dir_for_dbs, list_dir, add_workspace, create_workspace, duplicate_workspace, switch_workspace, forget_workspace, write_project_config, list_workspace_groups, create_workspace_group, move_workspace_group, rename_workspace_group, set_workspace_group_style, delete_workspace_group, assign_workspace_to_group, toggle_workspace_favorite, create_workspaces_from_dir,
            online_service_settings, save_online_service_settings, login_online_service, online_saved_login, logout_online_service, list_online_workspaces, create_online_workspace, open_online_workspace, delete_online_workspace, promote_online_cache_to_local, push_online_workspace, fetch_online_workspace, pull_online_workspace, sync_active_online_workspace,
            api_status, api_start, api_stop, api_token,
            automation_worker_get, automation_worker_save, automation_worker_run,
            companion_status, companion_set_enabled, companion_pairing_start, companion_pairing_cancel, companion_device_revoke,
            task_scripts_list, task_script_save, task_script_delete, task_script_run,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

// ---------------------------------------------------------------------------
// Compatibility tests
//
// Drive the same code paths as the Tauri IPC commands against a fresh SQLite
// file created from the preserved Unity DDL (`schema::SCHEMA`), so schema,
// query and mutation layers are verified end to end without launching the app.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod compatibility_tests {
    use super::{db, mutate, query};
    use rusqlite::params;
    use taskitty_model::{Board, MindMapThought, Note};

    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// Opens a throwaway database (fresh file per test run).
    fn open_test_db() -> db::AppDb {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // TASKITTY_TEST_POSTGRES runs these same tests against a real server,
        // each in its own schema.
        if let Ok(url) = std::env::var("TASKITTY_TEST_POSTGRES") {
            let schema = format!("t_{}_{n}", std::process::id());
            let bootstrap = crate::sql::PostgresConnection::connect(&url, None).unwrap();
            crate::sql::Connection::Postgres(bootstrap).execute_batch(&format!("CREATE SCHEMA {schema}")).unwrap();
            let separator = if url.contains('?') { '&' } else { '?' };
            return db::AppDb::open_postgres(&format!("{url}{separator}options=-csearch_path%3D{schema}"), None).expect("schema must apply cleanly");
        }
        let dir = std::env::temp_dir().join(format!("taskitty-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.sqlite");
        let _ = std::fs::remove_file(&path); // start clean on every run
        db::AppDb::open(&path).expect("Unity DDL must apply cleanly")
    }

    fn load(dbh: &db::AppDb, board_id: i64) -> Board {
        dbh.with_conn(|c| query::load_board(c, board_id)).unwrap()
    }

    /// Test fixtures opt into a working list explicitly; production board
    /// creation intentionally leaves new boards empty.
    fn create_board_with_list(dbh: &db::AppDb, name: &str) -> (i64, i64) {
        let board_id = dbh.with_conn(|c| mutate::create_board(c, name, None)).unwrap();
        let list_id = dbh.with_conn(|c| mutate::add_list(c, board_id, "To Do")).unwrap();
        (board_id, list_id)
    }

    /// Raw row count for a table (FK cascade checks).
    fn count(dbh: &db::AppDb, table: &str) -> i64 {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        dbh.with_conn(move |c| c.query_row(&sql, [], |r| r.get(0))).unwrap()
    }

    #[test]
    fn schema_keeps_unity_tables_and_column_names() {
        let dbh = open_test_db();

        let tables: Vec<String> = dbh
            .with_conn(|c| {
                let mut st = c.prepare(if c.is_postgres() { "SELECT table_name FROM information_schema.tables WHERE table_schema = current_schema()" } else { "SELECT name FROM sqlite_master WHERE type = 'table'" })?;
                let rows = st.query_map([], |r| -> Result<String, rusqlite::Error> { r.get(0) })?;
                rows.collect::<Result<Vec<_>, _>>()
            })
            .unwrap();
        for expected in [
            "board", "list", "card", "checklist", "todo", "comment", "tag", "member",
            "milestone", "milestonecategory", "attachment", "note", "card_tag",
            "card_milestone", "card_member", "card_attachment", "importedTask",
        ] {
            assert!(tables.iter().any(|t| t.eq_ignore_ascii_case(expected)), "missing table `{expected}`");
        }

        let cols: Vec<String> = dbh
            .with_conn(|c| {
                let mut st = c.prepare(if c.is_postgres() { "SELECT '', column_name FROM information_schema.columns WHERE table_schema = current_schema() AND table_name = 'card'" } else { "PRAGMA table_info(card)" })?;
                let rows = st.query_map([], |r| -> Result<String, rusqlite::Error> { r.get(1) })?;
                rows.collect::<Result<Vec<_>, _>>()
            })
            .unwrap();
        for expected in [
            "trelloCardId", "list_id", "position", "hasColor", "repeat_unit",
            "repeat_endDateTime", "hasDueDate", "due_datetime", "deleted",
        ] {
            assert!(cols.iter().any(|c| c.eq_ignore_ascii_case(expected)), "missing card.{expected}");
        }
    }

    #[test]
    fn boards_and_lists_lifecycle() {
        let dbh = open_test_db();

        // Creating a board is intentionally list-free.
        let bid: i64 = dbh.with_conn(|c| mutate::create_board(c, "Work", Some("desc"))).unwrap();
        assert_eq!(dbh.with_conn(|c| query::list_boards(c)).unwrap().len(), 1);

        // No default list is inserted.
        let board = load(&dbh, bid);
        assert!(board.lists.is_empty());

        // Add / rename an explicit list; positions start at zero and stay dense.
        let l2: i64 = dbh.with_conn(|c| mutate::add_list(c, bid, "Doing")).unwrap();
        dbh.with_conn(|c| mutate::rename_list(c, l2, "In Progress")).unwrap();
        dbh.with_conn(|c| mutate::rename_board(c, bid, "Work 2")).unwrap();

        let board = load(&dbh, bid);
        assert_eq!(board.name, "Work 2");
        assert_eq!(board.lists.len(), 1);
        assert_eq!(board.lists[0].name, "In Progress");
        assert_eq!(board.lists[0].position, 0);

        // Removing a board cascades its lists.
        dbh.with_conn(|c| mutate::remove_board(c, bid)).unwrap();
        assert_eq!(dbh.with_conn(|c| query::list_boards(c)).unwrap().len(), 0);
        assert_eq!(count(&dbh, "list"), 0);
    }

    #[test]
    fn board_workflow_routing_requires_a_list_from_the_same_board() {
        let dbh = open_test_db();
        let (board_a, list_a) = create_board_with_list(&dbh, "A");
        let (_board_b, list_b) = create_board_with_list(&dbh, "B");

        dbh.with_conn(|c| mutate::save_board_workflow_rules(c, board_a, true, list_a, false, list_a, false, list_a)).unwrap();
        let board = load(&dbh, board_a);
        assert!(board.move_card_on_mark_done);
        assert_eq!(board.move_card_on_mark_done_to_list_id, list_a);

        assert!(dbh.with_conn(|c| mutate::save_board_workflow_rules(c, board_a, true, list_b, false, list_a, false, list_a)).is_err());
    }

    #[test]
    fn board_auto_assign_tags_defaults_on_and_toggles() {
        let dbh = open_test_db();
        let board = dbh.with_conn(|c| mutate::create_board(c, "Auto", None)).unwrap();

        // Fresh boards ship with the option enabled (card 121).
        assert!(load(&dbh, board).auto_assign_suggested_tags);

        dbh.with_conn(|c| mutate::set_board_auto_assign_tags(c, board, false)).unwrap();
        assert!(!load(&dbh, board).auto_assign_suggested_tags);

        dbh.with_conn(|c| mutate::set_board_auto_assign_tags(c, board, true)).unwrap();
        assert!(load(&dbh, board).auto_assign_suggested_tags);
    }

    #[test]
    fn board_auto_assign_column_migrates_existing_workspaces() {
        // A workspace created before the auto tag option: the old DDL has no
        // board.autoAssignSuggestedTags column. Opening it must add the column
        // with its default of 1 (enabled) without touching existing rows.
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("taskitty-mig-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("legacy-auto.sqlite");
        let _ = std::fs::remove_file(&path);

        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            // Old board DDL (no autoAssignSuggestedTags column) plus the tables boards need.
            conn.execute_batch(
                "CREATE TABLE board (id INTEGER PRIMARY KEY, syncWithTrello BOOLEAN DEFAULT 0, trelloBoardId TEXT, \
                 lastTrelloBoardChangeCheckDateTime TEXT, name TEXT, description TEXT, hasBackgroundColor BOOLEAN DEFAULT 0, \
                 backgroundColor TEXT, backgroundImage BLOB, moveCardOnMarkDone BOOLEAN DEFAULT 0, \
                 moveCardOnMarkDoneToListId INTEGER DEFAULT 0, moveCardOnMarkDoing BOOLEAN DEFAULT 0, \
                 moveCardOnMarkDoingToListId INTEGER DEFAULT 0, moveCardOnMarkOnHold BOOLEAN DEFAULT 0, \
                 moveCardOnMarkOnHoldToListId INTEGER DEFAULT 0, deleted BOOLEAN DEFAULT 0);",
            )
            .unwrap();
            conn.execute("INSERT INTO board (name) VALUES ('Legacy')", rusqlite::params![]).unwrap();
        }

        let dbh = db::AppDb::open(&path).expect("migration must apply cleanly");
        let boards = dbh.with_conn(|c| query::list_boards(c)).unwrap();
        assert_eq!(boards.len(), 1);
        // The migrated row reads as enabled (column default 1), and the toggle works afterwards.
        assert!(boards[0].auto_assign_suggested_tags);
        let id = boards[0].id;
        dbh.with_conn(|c| mutate::set_board_auto_assign_tags(c, id, false)).unwrap();
        assert!(!dbh.with_conn(|c| query::load_board(c, id).unwrap()).auto_assign_suggested_tags);
    }

    #[test]
    fn board_color_cards_by_first_tag_defaults_off_and_toggles() {
        let dbh = open_test_db();
        let board = dbh.with_conn(|c| mutate::create_board(c, "Tagged", None)).unwrap();

        // Fresh boards ship with the option disabled (card 191).
        assert!(!load(&dbh, board).color_cards_by_first_tag);

        dbh.with_conn(|c| mutate::set_board_color_cards_by_first_tag(c, board, true)).unwrap();
        assert!(load(&dbh, board).color_cards_by_first_tag);

        dbh.with_conn(|c| mutate::set_board_color_cards_by_first_tag(c, board, false)).unwrap();
        assert!(!load(&dbh, board).color_cards_by_first_tag);
    }

    #[test]
    fn board_color_cards_column_migrates_existing_workspaces() {
        // A workspace created before the tag color option: the old DDL has no
        // board.colorCardsByFirstTag column. Opening it must add the column
        // with its default of 0 (off) without touching existing rows.
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("taskitty-mig-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("legacy-tagcolor.sqlite");
        let _ = std::fs::remove_file(&path);

        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            // Old board DDL (no colorCardsByFirstTag column) plus the tables boards need.
            conn.execute_batch(
                "CREATE TABLE board (id INTEGER PRIMARY KEY, syncWithTrello BOOLEAN DEFAULT 0, trelloBoardId TEXT, \
                 lastTrelloBoardChangeCheckDateTime TEXT, name TEXT, description TEXT, hasBackgroundColor BOOLEAN DEFAULT 0, \
                 backgroundColor TEXT, backgroundImage BLOB, moveCardOnMarkDone BOOLEAN DEFAULT 0, \
                 moveCardOnMarkDoneToListId INTEGER DEFAULT 0, moveCardOnMarkDoing BOOLEAN DEFAULT 0, \
                 moveCardOnMarkDoingToListId INTEGER DEFAULT 0, moveCardOnMarkOnHold BOOLEAN DEFAULT 0, \
                 moveCardOnMarkOnHoldToListId INTEGER DEFAULT 0, autoAssignSuggestedTags BOOLEAN DEFAULT 1, deleted BOOLEAN DEFAULT 0);",
            )
            .unwrap();
            conn.execute("INSERT INTO board (name) VALUES ('Legacy')", rusqlite::params![]).unwrap();
        }

        let dbh = db::AppDb::open(&path).expect("migration must apply cleanly");
        let boards = dbh.with_conn(|c| query::list_boards(c)).unwrap();
        assert_eq!(boards.len(), 1);
        // The migrated row reads as disabled (column default 0), and the toggle works afterwards.
        assert!(!boards[0].color_cards_by_first_tag);
        let id = boards[0].id;
        dbh.with_conn(|c| mutate::set_board_color_cards_by_first_tag(c, id, true)).unwrap();
        assert!(dbh.with_conn(|c| query::load_board(c, id).unwrap()).color_cards_by_first_tag);
    }

    #[test]
    fn moving_cards_into_workflow_target_lists_updates_their_status() {
        let dbh = open_test_db();
        let (board, source) = create_board_with_list(&dbh, "Flow");
        let done_list = dbh.with_conn(|c| mutate::add_list(c, board, "Done")).unwrap();
        let doing_list = dbh.with_conn(|c| mutate::add_list(c, board, "Doing")).unwrap();
        let hold_list = dbh.with_conn(|c| mutate::add_list(c, board, "On Hold")).unwrap();
        dbh.with_conn(|c| mutate::save_board_workflow_rules(c, board, true, done_list, true, doing_list, true, hold_list)).unwrap();

        let card = |id: i64| load(&dbh, board).lists.iter().flat_map(|l| l.tasks.iter()).find(|t| t.id == id).cloned().unwrap();

        // Moving into the Done target marks it done and stamps done_datetime.
        let t1 = dbh.with_conn(|c| mutate::add_task(c, source, "Ship it")).unwrap();
        dbh.with_conn(|c| mutate::move_task(c, t1, done_list, None)).unwrap();
        assert!(card(t1).done);
        assert!(card(t1).done_datetime.is_some());

        // Moving into the Doing target marks it doing.
        let t2 = dbh.with_conn(|c| mutate::add_task(c, source, "Build it")).unwrap();
        dbh.with_conn(|c| mutate::move_task(c, t2, doing_list, None)).unwrap();
        assert!(card(t2).doing);

        // Moving out of the Doing target clears doing.
        dbh.with_conn(|c| mutate::move_task(c, t2, source, None)).unwrap();
        let c2 = card(t2);
        assert!(!c2.doing);
        assert!(!c2.done);

        // Marking doing auto-moves to the Doing target; moving into the On-Hold
        // target then swaps doing for on-hold.
        dbh.with_conn(|c| mutate::toggle_card_flag(c, t2, mutate::CardFlag::Doing)).unwrap();
        assert!(card(t2).doing);
        dbh.with_conn(|c| mutate::move_task(c, t2, hold_list, None)).unwrap();
        let c3 = card(t2);
        assert!(!c3.doing);
        assert!(c3.on_hold);

        // Reordering within a list never touches status.
        dbh.with_conn(|c| mutate::move_task(c, t1, done_list, Some(0))).unwrap();
        assert!(card(t1).done);
    }

    #[test]
    fn bulk_moves_keep_order_and_visibility_is_persisted() {
        let dbh = open_test_db();
        let (board, source) = create_board_with_list(&dbh, "Bulk");
        let target = dbh.with_conn(|c| mutate::add_list(c, board, "Target")).unwrap();
        let first = dbh.with_conn(|c| mutate::add_task(c, source, "First")).unwrap();
        let second = dbh.with_conn(|c| mutate::add_task(c, source, "Second")).unwrap();
        dbh.with_conn(|c| mutate::add_task(c, target, "Existing")).unwrap();
        assert_eq!(dbh.with_conn(|c| mutate::move_all_tasks(c, source, target)).unwrap(), 2);
        let board_data = load(&dbh, board);
        let target_list = board_data.lists.iter().find(|list| list.id == target).unwrap();
        assert_eq!(target_list.tasks.iter().map(|task| task.name.as_str()).collect::<Vec<_>>(), vec!["Existing", "First", "Second"]);
        dbh.with_conn(|c| mutate::set_list_hidden(c, target, true)).unwrap();
        dbh.with_conn(|c| mutate::set_task_hidden(c, first, true)).unwrap();
        let board_data = load(&dbh, board);
        let target_list = board_data.lists.iter().find(|list| list.id == target).unwrap();
        assert!(target_list.hidden);
        assert!(target_list.tasks.iter().find(|task| task.id == first).unwrap().hidden);
        assert!(!target_list.tasks.iter().find(|task| task.id == second).unwrap().hidden);
    }

    #[test]
    fn filtered_list_page_counts_and_pages_only_matching_cards() {
        let dbh = open_test_db();
        let (_bid, l1) = create_board_with_list(&dbh, "Search");
        // 450 cards (more than two scan batches); every 10th is a "login" card,
        // and one deep card only mentions the word in its checklist.
        let mut ids = Vec::new();
        for n in 0..450 {
            let name = if n % 10 == 0 { format!("login bug {n}") } else { format!("card {n}") };
            ids.push(dbh.with_conn(|c| mutate::add_task(c, l1, &name)).unwrap());
        }
        dbh.with_conn(|c| mutate::add_checklist(c, ids[447], "Login checks")).unwrap();
        let now = db::now_utc();
        let filter = taskitty_model::PageFilter::for_list(
            &taskitty_model::CardFilter { search_query: "LOGIN".into(), ..Default::default() },
            None,
        );

        let first = dbh.with_conn(|c| query::list_page_filtered(c, l1, 0, 32, filter.as_ref(), &now)).unwrap();
        assert_eq!(first.task_total, 450, "task_total stays the unfiltered count");
        assert_eq!(first.match_total, Some(46), "45 named matches + the checklist match");
        assert_eq!(first.tasks.len(), 32);
        assert!(first.tasks.iter().all(|t| t.name.starts_with("login bug")));

        // Offsets index the matches: the tail page ends with the deep checklist card.
        let tail = dbh.with_conn(|c| query::list_page_filtered(c, l1, 32, 32, filter.as_ref(), &now)).unwrap();
        assert_eq!(tail.tasks.len(), 14);
        assert_eq!(tail.tasks.last().map(|t| t.id), Some(ids[447]));

        // Every word has to match; a column search narrows the board filter further.
        let none = taskitty_model::PageFilter::for_list(&taskitty_model::CardFilter { search_query: "login crash".into(), ..Default::default() }, None);
        let empty = dbh.with_conn(|c| query::list_page_filtered(c, l1, 0, 32, none.as_ref(), &now)).unwrap();
        assert_eq!((empty.match_total, empty.tasks.len()), (Some(0), 0));
        let narrowed = taskitty_model::PageFilter::for_list(&taskitty_model::CardFilter { search_query: "login".into(), ..Default::default() }, Some("440"));
        let one = dbh.with_conn(|c| query::list_page_filtered(c, l1, 0, 32, narrowed.as_ref(), &now)).unwrap();
        assert_eq!(one.tasks.iter().map(|t| t.name.clone()).collect::<Vec<_>>(), vec!["login bug 440"]);

        // Without a filter it is the plain page (no match_total).
        let plain = dbh.with_conn(|c| query::list_page_filtered(c, l1, 0, 3, None, &now)).unwrap();
        assert_eq!((plain.match_total, plain.tasks.len()), (None, 3));
    }

    #[test]
    fn lazy_board_queries_metadata_pages_and_detail() {
        let dbh = open_test_db();
        let (bid, l1) = create_board_with_list(&dbh, "Lazy");
        let mut ids = Vec::new();
        for n in 0..7 {
            ids.push(dbh.with_conn(|c| mutate::add_task(c, l1, &format!("task-{n}"))).unwrap());
        }

        // Metadata: lists carry authoritative counts but no tasks; tags come along.
        let meta = dbh.with_conn(|c| query::board_lists(c, bid)).unwrap();
        assert_eq!(meta.id, bid);
        assert_eq!(meta.lists.len(), 1);
        assert_eq!(meta.lists[0].id, l1);
        assert_eq!(meta.lists[0].task_total, 7);
        assert!(meta.lists[0].tasks.is_empty());
        dbh.with_conn(|c| mutate::create_tag(c, bid, "urgent", Some("#ff5555"))).unwrap();
        let meta = dbh.with_conn(|c| query::board_lists(c, bid)).unwrap();
        assert_eq!(meta.tags.len(), 1);

        // Pages: dense-position windows in stable order, with details attached.
        let first = dbh.with_conn(|c| query::list_page(c, l1, 0, 3)).unwrap();
        assert_eq!(first.task_total, 7);
        assert_eq!(first.tasks.len(), 3);
        assert_eq!(first.tasks.iter().map(|t| t.name.clone()).collect::<Vec<_>>(), vec!["task-0", "task-1", "task-2"]);
        let second = dbh.with_conn(|c| query::list_page(c, l1, 3, 5)).unwrap(); // clamped to remaining 4
        assert_eq!(second.tasks.iter().map(|t| t.name.clone()).collect::<Vec<_>>(), vec!["task-3", "task-4", "task-5", "task-6"]);
        let beyond = dbh.with_conn(|c| query::list_page(c, l1, 70, 10)).unwrap(); // past the end → empty page
        assert!(beyond.tasks.is_empty());

        // Detail: one card with nested data attached through the same path.
        dbh.with_conn(|c| mutate::add_checklist(c, ids[4], "check")).unwrap();
        let detail = dbh.with_conn(|c| query::task_detail(c, ids[4])).unwrap();
        assert_eq!(detail.id, ids[4]);
        assert_eq!(detail.checklists.len(), 1);
        assert!(dbh.with_conn(|c| query::task_detail(c, 9_999_999)).is_err());

        // The full load stamps the same authoritative counts.
        let full = dbh.with_conn(|c| query::load_board(c, bid)).unwrap();
        assert_eq!(full.lists[0].task_total, 7);
    }

    #[test]
    fn tags_stay_on_the_cards_board() {
        let dbh = open_test_db();
        let (b1, l1) = create_board_with_list(&dbh, "One");
        let (b2, l2) = create_board_with_list(&dbh, "Two");
        let t1: i64 = dbh.with_conn(|c| mutate::add_task(c, l1, "a")).unwrap();
        let t2: i64 = dbh.with_conn(|c| mutate::add_task(c, l2, "b")).unwrap();
        let foreign: i64 = dbh.with_conn(|c| mutate::create_tag(c, b1, "Zebra", Some("#123456"))).unwrap();
        let tag_names = |bid: i64| load(&dbh, bid).tags.iter().map(|t| t.name.clone()).collect::<Vec<_>>();

        // Linking another board's tag resolves to (and creates) the local one.
        let linked = dbh.with_conn(|c| mutate::add_tag_to_card(c, t2, foreign)).unwrap();
        assert_ne!(linked, foreign);
        assert_eq!(tag_names(b2).iter().filter(|n| *n == "Zebra").count(), 1);
        assert_eq!(load(&dbh, b2).lists[0].tasks[0].tags[0].id, linked);
        assert_eq!(dbh.with_conn(|c| mutate::add_tag_to_card(c, t2, foreign)).unwrap(), linked);

        // Moving a card onto another board carries its tags by name.
        let own: i64 = dbh.with_conn(|c| mutate::create_tag(c, b1, "Moose", None)).unwrap();
        dbh.with_conn(|c| mutate::add_tag_to_card(c, t1, own)).unwrap();
        dbh.with_conn(|c| mutate::move_task(c, t1, l2, None)).unwrap();
        let moved = load(&dbh, b2).lists[0].tasks.iter().find(|t| t.id == t1).unwrap().tags.clone();
        assert_eq!(moved.len(), 1);
        assert_eq!(moved[0].name, "Moose"); // card tags load filtered by the card's board
        assert_eq!(tag_names(b2).iter().filter(|n| *n == "Moose").count(), 1);

        // Legacy foreign links (written before validation) are repaired on open.
        dbh.with_conn(|c| c.execute("INSERT INTO card_tag (card_id, tag_id) VALUES (?, ?)", rusqlite::params![t2, own])).unwrap();
        assert_eq!(dbh.with_conn(|c| mutate::repair_cross_board_tags(c)).unwrap(), 1);
        assert_eq!(dbh.with_conn(|c| mutate::repair_cross_board_tags(c)).unwrap(), 0);
        let mut names: Vec<_> = load(&dbh, b2).lists[0].tasks.iter().find(|t| t.id == t2).unwrap()
            .tags.iter().map(|t| t.name.clone()).collect();
        names.sort();
        assert_eq!(names, vec!["Moose", "Zebra"]);
    }

    #[test]
    fn tasks_add_move_save_toggle_delete() {
        let dbh = open_test_db();
        let (bid, l1) = create_board_with_list(&dbh, "Work");
        let l2: i64 = dbh.with_conn(|c| mutate::add_list(c, bid, "Doing")).unwrap();

        dbh.with_conn(|c| mutate::add_task(c, l1, "a")).unwrap(); // first card in list 1
        let t2: i64 = dbh.with_conn(|c| mutate::add_task(c, l1, "b")).unwrap();
        let t3: i64 = dbh.with_conn(|c| mutate::add_task(c, l2, "c")).unwrap();

        // Positions are dense per list after creation.
        let board = load(&dbh, bid);
        let names = |l: &taskitty_model::List| {
            l.tasks.iter().map(|t| t.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(names(&board.lists[0]), vec!["a", "b"]);
        assert_eq!(names(&board.lists[1]), vec!["c"]);

        // Move b to the front of list 2; both lists must renumber densely.
        dbh.with_conn(|c| mutate::move_task(c, t2, l2, Some(0))).unwrap();
        let board = load(&dbh, bid);
        assert_eq!(names(&board.lists[0]), vec!["a"]);
        assert_eq!(names(&board.lists[1]), vec!["b", "c"]);
        for (pos, t) in board.lists[1].tasks.iter().enumerate() {
            assert_eq!(t.position, pos as i64);
        }

        // Move c to the end of list 1.
        dbh.with_conn(|c| mutate::move_task(c, t3, l1, None)).unwrap();
        let board = load(&dbh, bid);
        assert_eq!(names(&board.lists[0]), vec!["a", "c"]);

        // Scalar edit round-trip (Unity's SaveChanges equivalent).
        let mut task = board.lists[0].tasks[0].clone();
        task.name = "edited".into();
        task.description = Some("desc".into());
        task.repeat = true;
        task.repeat_interval = 2;
        task.repeat_unit = Some("day".into());
        task.repeat_day_of_week = 4;
        task.repeat_ordinal_in_month = 2;
        task.repeat_month_of_year = 8;
        task.repeat_end_date_time = Some("2026-12-31T12:00:00.000Z".into());
        dbh.with_conn(|c| mutate::save_task(c, &task)).unwrap();
        let board = load(&dbh, bid);
        let t = &board.lists[0].tasks[0];
        assert_eq!(t.name, "edited");
        assert_eq!(t.description.as_deref(), Some("desc"));
        assert!(t.repeat && t.repeat_interval == 2 && t.repeat_unit.as_deref() == Some("day"));
        assert_eq!(t.repeat_day_of_week, 4);
        assert_eq!(t.repeat_ordinal_in_month, 2);
        assert_eq!(t.repeat_month_of_year, 8);
        assert_eq!(t.repeat_end_date_time.as_deref(), Some("2026-12-31T12:00:00.000Z"));

        // Toggle done stamps the datetime; un-done clears it.
        let now_done: bool = dbh.with_conn(|c| mutate::toggle_done(c, task.id)).unwrap();
        assert!(now_done);
        let board = load(&dbh, bid);
        assert!(board.lists[0].tasks[0].done);
        assert!(board.lists[0].tasks[0].done_datetime.is_some());
        let now_done: bool = dbh.with_conn(|c| mutate::toggle_done(c, task.id)).unwrap();
        assert!(!now_done);
        let board = load(&dbh, bid);
        assert!(!board.lists[0].tasks[0].done);
        assert!(board.lists[0].tasks[0].done_datetime.is_none());

        // Deleting a card removes it from the board graph.
        dbh.with_conn(|c| mutate::delete_task(c, task.id)).unwrap();
        let board = load(&dbh, bid);
        assert_eq!(names(&board.lists[0]), vec!["c"]);
    }

    #[test]
    fn task_card_color_round_trip() {
        let dbh = open_test_db();
        let (bid, l1) = create_board_with_list(&dbh, "Colors");
        dbh.with_conn(|c| mutate::add_task(c, l1, "colored card")).unwrap();

        // Setting a custom color persists both Unity fields (hasTaskColor + taskColor).
        let mut task = load(&dbh, bid).lists[0].tasks[0].clone();
        assert!(!task.has_color && task.color.is_none());
        task.has_color = true;
        task.color = Some("#3478c7".into());
        dbh.with_conn(|c| mutate::save_task(c, &task)).unwrap();
        let t = &load(&dbh, bid).lists[0].tasks[0];
        assert!(t.has_color);
        assert_eq!(t.color.as_deref(), Some("#3478c7"));

        // Clearing keeps the last hex (Unity compatibility) but flips hasColor off.
        let mut task = t.clone();
        task.has_color = false;
        dbh.with_conn(|c| mutate::save_task(c, &task)).unwrap();
        let t = &load(&dbh, bid).lists[0].tasks[0];
        assert!(!t.has_color);
        assert_eq!(t.color.as_deref(), Some("#3478c7"));

        // A second save with a different color replaces the stored hex.
        let mut task = t.clone();
        task.has_color = true;
        task.color = Some("#2f8a65".into());
        dbh.with_conn(|c| mutate::save_task(c, &task)).unwrap();
        let t = &load(&dbh, bid).lists[0].tasks[0];
        assert!(t.has_color);
        assert_eq!(t.color.as_deref(), Some("#2f8a65"));
    }

    #[test]
    fn list_color_round_trip() {
        let dbh = open_test_db();
        let (bid, l1) = create_board_with_list(&dbh, "List colors");

        // New lists have no custom color; the schema default hex is present but inactive.
        assert!(!load(&dbh, bid).lists[0].has_color);
        assert_eq!(load(&dbh, bid).lists[0].color.as_deref(), Some("#B2BEB5"));

        // Setting a custom color persists both Unity fields (hasColor + color).
        dbh.with_conn(|c| mutate::set_list_color(c, l1, true, Some("#3478c7"))).unwrap();
        let l = &load(&dbh, bid).lists[0];
        assert!(l.has_color);
        assert_eq!(l.color.as_deref(), Some("#3478c7"));

        // Clearing keeps the last hex (Unity compatibility) but flips hasColor off.
        dbh.with_conn(|c| mutate::set_list_color(c, l1, false, Some("#3478c7"))).unwrap();
        let l = &load(&dbh, bid).lists[0];
        assert!(!l.has_color);
        assert_eq!(l.color.as_deref(), Some("#3478c7"));

        // A second save with a different color replaces the stored hex.
        dbh.with_conn(|c| mutate::set_list_color(c, l1, true, Some("#2f8a65"))).unwrap();
        let l = &load(&dbh, bid).lists[0];
        assert!(l.has_color);
        assert_eq!(l.color.as_deref(), Some("#2f8a65"));
    }

    #[test]
    fn checklists_todos_comments_tags_members() {
        let dbh = open_test_db();
        let member_id: i64 = dbh.with_conn(|c| mutate::create_member(c, "Rainer", None)).unwrap();
        assert_eq!(dbh.with_conn(|c| mutate::list_members(c)).unwrap().len(), 1);

        let (bid, l1) = create_board_with_list(&dbh, "Work");
        let t1: i64 = dbh.with_conn(|c| mutate::add_task(c, l1, "task")).unwrap();

        // Checklists + todos (FK cascade on checklist removal).
        let ck: i64 = dbh.with_conn(|c| mutate::add_checklist(c, t1, "AC")).unwrap();
        let td1: i64 = dbh.with_conn(|c| mutate::add_todo(c, ck, "one")).unwrap();
        let td2: i64 = dbh.with_conn(|c| mutate::add_todo(c, ck, "two")).unwrap();
        assert!(dbh.with_conn(|c| mutate::toggle_todo(c, td1)).unwrap());
        dbh.with_conn(|c| mutate::rename_checklist(c, ck, "AC renamed")).unwrap();
        dbh.with_conn(|c| mutate::rename_todo(c, td2, "two renamed")).unwrap();

        let mut board = load(&dbh, bid);
        let task = &mut board.lists[0].tasks[0];
        assert_eq!(task.checklists.len(), 1);
        assert_eq!(task.checklists[0].name, "AC renamed");
        assert_eq!(task.checklists[0].todos.len(), 2);
        assert!(task.checklists[0].todos[0].done);
        // Renaming one item leaves its sibling untouched.
        assert_eq!(task.checklists[0].todos[1].name, "two renamed");

        dbh.with_conn(|c| mutate::remove_todo(c, td2)).unwrap();
        dbh.with_conn(|c| mutate::remove_checklist(c, ck)).unwrap();
        let board = load(&dbh, bid);
        assert!(board.lists[0].tasks[0].checklists.is_empty());
        assert_eq!(count(&dbh, "todo"), 0); // cascaded

        // Comments (authored by the first member; timestamps stamped).
        let cid: i64 = dbh.with_conn(|c| mutate::add_comment(c, t1, "hello")).unwrap();
        let board = load(&dbh, bid);
        let comment = &board.lists[0].tasks[0].comments[0];
        assert_eq!(comment.id, cid);
        assert_eq!(comment.message, "hello");
        assert_eq!(comment.author_id, Some(member_id));
        assert!(!comment.added_datetime.is_empty());
        // Edit rewrites the message and stamps edited_datetime; unknown ids report 0 rows.
        assert_eq!(dbh.with_conn(|c| mutate::edit_comment(c, cid, "edited")).unwrap(), 1);
        let board = load(&dbh, bid);
        let comment = &board.lists[0].tasks[0].comments[0];
        assert_eq!(comment.message, "edited");
        assert!(!comment.edited_datetime.is_empty());
        assert_eq!(dbh.with_conn(|c| mutate::edit_comment(c, 99_999, "nope")).unwrap(), 0);

        assert_eq!(dbh.with_conn(|c| mutate::delete_comment(c, cid)).unwrap(), 1);
        let board = load(&dbh, bid);
        assert!(board.lists[0].tasks[0].comments.is_empty());

        // Members can be assigned, edited, and removed without leaving stale
        // card_member rows behind (the Unity DDL owns that cascade).
        dbh.with_conn(|c| mutate::add_member_to_card(c, t1, member_id)).unwrap();
        dbh.with_conn(|c| mutate::add_member_to_card(c, t1, member_id)).unwrap(); // idempotent
        assert_eq!(load(&dbh, bid).lists[0].tasks[0].members.len(), 1);
        assert_eq!(dbh.with_conn(|c| mutate::save_member(c, member_id, "Rainer K.", Some("Owner"))).unwrap(), 1);
        assert_eq!(dbh.with_conn(|c| mutate::save_member_avatar(c, member_id, Some(&[0x89, b'P', b'N', b'G']))).unwrap(), 1);
        assert_eq!(dbh.with_conn(|c| mutate::list_members(c)).unwrap()[0].avatar.as_deref(), Some(&[0x89, b'P', b'N', b'G'][..]));
        let board = load(&dbh, bid);
        assert_eq!(board.lists[0].tasks[0].members[0].name, "Rainer K.");
        assert_eq!(board.lists[0].tasks[0].members[0].description.as_deref(), Some("Owner"));
        assert_eq!(dbh.with_conn(|c| mutate::remove_member(c, member_id)).unwrap(), 1);
        assert_eq!(dbh.with_conn(|c| mutate::remove_member(c, member_id)).unwrap(), 0);
        assert!(load(&dbh, bid).lists[0].tasks[0].members.is_empty());

        // Board tags + card links (link is idempotent).
        let tag_id: i64 = dbh.with_conn(|c| mutate::create_tag(c, bid, "bug", Some("#ff0000"))).unwrap();
        dbh.with_conn(|c| mutate::add_tag_to_card(c, t1, tag_id)).unwrap();
        dbh.with_conn(|c| mutate::add_tag_to_card(c, t1, tag_id)).unwrap(); // no duplicate
        let board = load(&dbh, bid);
        assert_eq!(board.tags.len(), 1);
        assert_eq!(board.tags[0].name, "bug");
        assert_eq!(board.lists[0].tasks[0].tags.len(), 1);

        let mut estimated = board.tags[0].clone();
        estimated.use_estimated_completion_duration = true;
        estimated.min_estimated_completion_time_unit = Some("hours".into());
        estimated.min_estimated_completion_time = 2.0;
        estimated.max_estimated_completion_time_unit = Some("hours".into());
        estimated.max_estimated_completion_time = 5.0;
        dbh.with_conn(|c| mutate::save_tag(c, &estimated)).unwrap();
        let board = load(&dbh, bid);
        let saved = &board.tags[0];
        assert!(saved.use_estimated_completion_duration);
        assert_eq!(saved.min_estimated_completion_time, 2.0);
        assert_eq!(saved.max_estimated_completion_time, 5.0);

        dbh.with_conn(|c| mutate::remove_tag_from_card(c, t1, tag_id)).unwrap();
        dbh.with_conn(|c| mutate::remove_tag(c, tag_id)).unwrap();
        let board = load(&dbh, bid);
        assert!(board.tags.is_empty());
        assert!(board.lists[0].tasks[0].tags.is_empty());
    }

    #[test]
    fn find_task_for_comment_resolves_owner_and_rejects_unknown_ids() {
        let dbh = open_test_db();
        let (_bid, l1) = create_board_with_list(&dbh, "Work");
        let t1: i64 = dbh.with_conn(|c| mutate::add_task(c, l1, "task")).unwrap();

        // A comment resolves to the card that owns it.
        let cid: i64 = dbh.with_conn(|c| mutate::add_comment(c, t1, "hello")).unwrap();
        assert_eq!(dbh.with_conn(|c| query::find_task_for_comment(c, cid)).unwrap(), t1);

        // Unknown ids (never inserted or hard-deleted) report no rows.
        assert!(dbh.with_conn(|c| query::find_task_for_comment(c, 99_999)).is_err());
        dbh.with_conn(|c| mutate::delete_comment(c, cid)).unwrap();
        assert!(dbh.with_conn(|c| query::find_task_for_comment(c, cid)).is_err());
    }

    #[test]
    fn data_survives_reopen_and_removes_cascade() {
        // Create content, drop the handle, reopen: DDL is idempotent and the
        // data (written with Unity column names) must still load.
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("taskitty-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("reopen.sqlite");
        let _ = std::fs::remove_file(&path);

        {
            let dbh = db::AppDb::open(&path).unwrap();
            let (bid, l1) = create_board_with_list(&dbh, "Persist");
            let t1: i64 = dbh.with_conn(|c| mutate::add_task(c, l1, "kept")).unwrap();
            assert!(load(&dbh, bid)
                .lists[0]
                .tasks
                .iter()
                .any(|t| t.id == t1));
        }

        let dbh = db::AppDb::open(&path).expect("re-open must not fail on existing DDL");
        let boards = dbh.with_conn(|c| query::list_boards(c)).unwrap();
        assert_eq!(boards.len(), 1);
        let board_id = boards[0].id;
        let board = load(&dbh, board_id);
        assert_eq!(board.lists[0].tasks[0].name, "kept");

        // Removing a list cascades its tasks.
        let l2: i64 = dbh.with_conn(|c| mutate::add_list(c, board_id, "More")).unwrap();
        let t2: i64 = dbh.with_conn(|c| mutate::add_task(c, l2, "doomed")).unwrap();
        assert_eq!(count(&dbh, "card"), 2);
        dbh.with_conn(|c| mutate::remove_list(c, l2)).unwrap();
        let _ = t2;
        assert_eq!(count(&dbh, "card"), 1);
    }

    #[test]
    fn move_list_renumbers_positions_densely() {
        let dbh = open_test_db();
        let (bid, l1) = create_board_with_list(&dbh, "Moves");
        let l2: i64 = dbh.with_conn(|c| mutate::add_list(c, bid, "Second")).unwrap();
        let l3: i64 = dbh.with_conn(|c| mutate::add_list(c, bid, "Third")).unwrap();
        let order = |dbh: &db::AppDb| -> Vec<i64> {
            load(dbh, bid).lists.iter().map(|l| l.id).collect()
        };

        assert_eq!(order(&dbh), vec![l1, l2, l3]);

        // Insert before the third list.
        dbh.with_conn(|c| mutate::move_list(c, l1, Some(l3))).unwrap();
        let board = load(&dbh, bid);
        assert_eq!(board.lists.iter().map(|l| l.id).collect::<Vec<_>>(), vec![l2, l1, l3]);
        assert_eq!(board.lists.iter().map(|l| l.position).collect::<Vec<_>>(), vec![0, 1, 2]);

        // Dropped on itself: no-op.
        dbh.with_conn(|c| mutate::move_list(c, l2, Some(l2))).unwrap();
        assert_eq!(order(&dbh), vec![l2, l1, l3]);

        // Back to the front.
        dbh.with_conn(|c| mutate::move_list(c, l1, Some(l2))).unwrap();
        assert_eq!(order(&dbh), vec![l1, l2, l3]);

        // To the end (None).
        dbh.with_conn(|c| mutate::move_list(c, l1, None)).unwrap();
        assert_eq!(order(&dbh), vec![l2, l3, l1]);
    }

    #[test]
    fn move_board_reorders_sidebar_boards() {
        let dbh = open_test_db();
        let b1: i64 = dbh.with_conn(|c| mutate::create_board(c, "First", None)).unwrap();
        let b2: i64 = dbh.with_conn(|c| mutate::create_board(c, "Second", None)).unwrap();
        let b3: i64 = dbh.with_conn(|c| mutate::create_board(c, "Third", None)).unwrap();
        let order = |dbh: &db::AppDb| -> Vec<i64> {
            dbh.with_conn(|c| query::list_boards(c).unwrap().into_iter().map(|b| b.id).collect())
        };

        assert_eq!(order(&dbh), vec![b1, b2, b3]);

        // Insert the first board before the third.
        dbh.with_conn(|c| mutate::move_board(c, b1, Some(b3))).unwrap();
        let boards = dbh.with_conn(|c| query::list_boards(c).unwrap());
        assert_eq!(boards.iter().map(|b| b.id).collect::<Vec<_>>(), vec![b2, b1, b3]);

        // Dropped on itself: no-op.
        dbh.with_conn(|c| mutate::move_board(c, b2, Some(b2))).unwrap();
        assert_eq!(order(&dbh), vec![b2, b1, b3]);

        // Back to the front.
        dbh.with_conn(|c| mutate::move_board(c, b1, Some(b2))).unwrap();
        assert_eq!(order(&dbh), vec![b1, b2, b3]);

        // To the end (None).
        dbh.with_conn(|c| mutate::move_board(c, b1, None)).unwrap();
        assert_eq!(order(&dbh), vec![b2, b3, b1]);
    }

    #[test]
    fn board_position_column_migrates_existing_workspaces() {
        // A workspace created before sidebar reordering: the old Unity DDL has
        // no board.position column. Opening it must add and backfill it from
        // rowid order without touching anything else.
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("taskitty-mig-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("legacy.sqlite");
        let _ = std::fs::remove_file(&path);

        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            // Old board DDL (no position column) plus the tables boards need.
            conn.execute_batch(
                "CREATE TABLE board (id INTEGER PRIMARY KEY, syncWithTrello BOOLEAN DEFAULT 0, trelloBoardId TEXT, \
                 lastTrelloBoardChangeCheckDateTime TEXT, name TEXT, description TEXT, hasBackgroundColor BOOLEAN DEFAULT 0, \
                 backgroundColor TEXT, backgroundImage BLOB, moveCardOnMarkDone BOOLEAN DEFAULT 0, \
                 moveCardOnMarkDoneToListId INTEGER DEFAULT 0, moveCardOnMarkDoing BOOLEAN DEFAULT 0, \
                 moveCardOnMarkDoingToListId INTEGER DEFAULT 0, moveCardOnMarkOnHold BOOLEAN DEFAULT 0, \
                 moveCardOnMarkOnHoldToListId INTEGER DEFAULT 0, deleted BOOLEAN DEFAULT 0);",
            )
            .unwrap();
            for name in ["Alpha", "Beta", "Gamma"] {
                conn.execute("INSERT INTO board (name) VALUES (?)", rusqlite::params![name]).unwrap();
            }
        }

        let dbh = db::AppDb::open(&path).expect("migration must apply cleanly");
        let boards = dbh.with_conn(|c| query::list_boards(c)).unwrap();
        assert_eq!(
            boards.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
            vec!["Alpha", "Beta", "Gamma"] // rowid order preserved by the backfill
        );
        // Reordering works after the migration.
        let ids: Vec<i64> = boards.iter().map(|b| b.id).collect();
        dbh.with_conn(|c| mutate::move_board(c, ids[0], Some(ids[2]))).unwrap();
        assert_eq!(
            dbh.with_conn(|c| query::list_boards(c).unwrap()).iter().map(|b| b.id).collect::<Vec<_>>(),
            vec![ids[1], ids[0], ids[2]]
        );
    }

    #[test]
    fn move_list_to_another_board_keeps_cards_and_reindexes_source() {
        let dbh = open_test_db();
        let (source, source_first) = create_board_with_list(&dbh, "Source");
        let target: i64 = dbh.with_conn(|c| mutate::create_board(c, "Target", None)).unwrap();
        let moved: i64 = dbh.with_conn(|c| mutate::add_list(c, source, "Move me")).unwrap();
        let card: i64 = dbh.with_conn(|c| mutate::add_task(c, moved, "Travels with list")).unwrap();

        dbh.with_conn(|c| mutate::move_list_to_board(c, moved, target)).unwrap();

        let source_board = load(&dbh, source);
        assert_eq!(source_board.lists.iter().map(|list| list.id).collect::<Vec<_>>(), vec![source_first]);
        assert_eq!(source_board.lists[0].position, 0);
        let target_board = load(&dbh, target);
        let moved_list = target_board.lists.iter().find(|list| list.id == moved).unwrap();
        assert!(moved_list.tasks.iter().any(|task| task.id == card));
    }

    #[test]
    fn milestone_follows_its_tasks_done_state() {
        let dbh = open_test_db();
        let (_bid, lid) = create_board_with_list(&dbh, "Sync");
        let a: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "a")).unwrap();
        let b: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "b")).unwrap();
        let cat: i64 = dbh.with_conn(|c| mutate::add_milestone_category(c, "Release")).unwrap();
        let ms: i64 = dbh.with_conn(|c| mutate::add_milestone(c, cat, "GA")).unwrap();
        let is_done = |dbh: &db::AppDb| -> bool {
            dbh.with_conn(|c| c.query_row("SELECT done FROM milestone WHERE id = ?", [ms], |r| r.get::<_, i64>(0))).unwrap() != 0
        };
        dbh.with_conn(|c| mutate::link_card_to_milestone(c, a, ms)).unwrap();
        dbh.with_conn(|c| mutate::link_card_to_milestone(c, b, ms)).unwrap();
        assert!(!is_done(&dbh));

        // One of two done: still open. Both done (toggle and API-style set): done.
        dbh.with_conn(|c| mutate::toggle_done(c, a)).unwrap();
        assert!(!is_done(&dbh));
        dbh.with_conn(|c| mutate::set_card_flag(c, b, mutate::CardFlag::Done, true)).unwrap();
        assert!(is_done(&dbh), "the last linked task done completes the milestone");

        // Reopening a task reopens the milestone; a full save does the same.
        dbh.with_conn(|c| mutate::toggle_done(c, b)).unwrap();
        assert!(!is_done(&dbh));
        let mut tb = dbh.with_conn(|c| query::task_detail(c, b)).unwrap();
        tb.done = true;
        dbh.with_conn(|c| mutate::save_task(c, &tb)).unwrap();
        assert!(is_done(&dbh), "an editor save that marks the task done completes it");

        // Linking an open task reopens it; unlinking or deleting that task completes it again.
        let c3: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "late")).unwrap();
        dbh.with_conn(|c| mutate::link_card_to_milestone(c, c3, ms)).unwrap();
        assert!(!is_done(&dbh));
        dbh.with_conn(|c| mutate::unlink_card_from_milestone(c, c3, ms)).unwrap();
        assert!(is_done(&dbh));
        dbh.with_conn(|c| mutate::link_card_to_milestone(c, c3, ms)).unwrap();
        dbh.with_conn(|c| mutate::delete_task(c, c3)).unwrap();
        assert!(is_done(&dbh));

        // A milestone the user reopens by hand stays open until a task changes.
        dbh.with_conn(|c| mutate::toggle_milestone_done(c, ms)).unwrap();
        assert!(!is_done(&dbh));
        let reopened = dbh.with_conn(|c| crate::milestone_sync::complete_delivered_once(c)).unwrap();
        assert_eq!(reopened, 0, "the one-time reconcile already ran when the workspace opened");
        assert!(!is_done(&dbh));
    }

    /// Another connection to the workspace behind `dbh`, the way a second client
    /// (the local API, another desktop, the Unity app) opens it.
    fn open_again(dbh: &db::AppDb) -> db::AppDb {
        let reference = dbh.path.to_string_lossy().into_owned();
        if crate::sql::is_postgres_url(&reference) {
            db::AppDb::open_postgres(&reference, None).expect("the workspace opens a second time")
        } else {
            db::AppDb::open(&dbh.path).expect("the workspace opens a second time")
        }
    }

    fn milestone_done(dbh: &db::AppDb, milestone_id: i64) -> bool {
        dbh.with_conn(|c| c.query_row("SELECT done FROM milestone WHERE id = ?", [milestone_id], |r| r.get::<_, i64>(0))).unwrap() != 0
    }

    /// Leaves the workspace the way a build from before task #355 would have: a
    /// milestone that is still open although its only task is done, and no
    /// record that the one-time reconcile ever ran. Returns the milestone.
    fn delivered_milestone_never_reconciled(dbh: &db::AppDb) -> i64 {
        let (_bid, lid) = create_board_with_list(dbh, "Delivered");
        let task: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "shipped")).unwrap();
        let cat: i64 = dbh.with_conn(|c| mutate::add_milestone_category(c, "Release")).unwrap();
        let ms: i64 = dbh.with_conn(|c| mutate::add_milestone(c, cat, "GA")).unwrap();
        dbh.with_conn(|c| mutate::toggle_done(c, task)).unwrap();
        dbh.with_conn(|c| mutate::link_card_to_milestone(c, task, ms)).unwrap();
        dbh.with_conn(|c| c.execute("UPDATE milestone SET done = 0 WHERE id = ?", [ms])).unwrap();
        dbh.with_conn(|c| c.execute("DELETE FROM workspace_setting WHERE key = ?", [crate::milestone_sync::RECONCILED_KEY])).unwrap();
        ms
    }

    #[test]
    fn opening_a_workspace_completes_delivered_milestones_once() {
        let dbh = open_test_db();
        let ms = delivered_milestone_never_reconciled(&dbh);

        let second = open_again(&dbh);
        assert!(milestone_done(&second, ms), "opening the workspace runs the one-time reconcile");

        // Reopened by hand, it stays open however often the workspace is opened.
        second.with_conn(|c| mutate::toggle_milestone_done(c, ms)).unwrap();
        let third = open_again(&dbh);
        assert!(!milestone_done(&third, ms), "later opens leave milestone flags alone");
    }

    #[test]
    fn clients_opening_at_the_same_moment_reconcile_once() {
        use crate::milestone_sync::{complete_delivered_once, RECONCILED_KEY};
        const CLAIM: &str = "INSERT INTO workspace_setting (key, value) VALUES (?, '1') ON CONFLICT DO NOTHING";
        // Long enough for the second client to reach the claim and start waiting.
        const SECOND_CLIENT_HEAD_START: std::time::Duration = std::time::Duration::from_millis(300);

        let first = open_test_db();
        let mut second = open_again(&first);
        let ms = delivered_milestone_never_reconciled(&first);

        // The first client has claimed the reconcile and is still inside its
        // transaction when the second one arrives. Here it never runs the update,
        // so a milestone that ends up done was completed by the second client.
        for first_client_succeeds in [true, false] {
            let mut conn = first.conn();
            let tx = conn.transaction().unwrap();
            assert_eq!(tx.execute(CLAIM, [RECONCILED_KEY]).unwrap(), 1);
            let waiting = std::thread::spawn(move || {
                let changed = second.with_conn(|c| complete_delivered_once(c)).unwrap();
                (changed, second)
            });
            std::thread::sleep(SECOND_CLIENT_HEAD_START);
            assert!(!waiting.is_finished(), "the second client waits for the first one's transaction");

            let changed;
            if first_client_succeeds {
                tx.commit().unwrap();
                (changed, second) = waiting.join().unwrap();
                assert_eq!(changed, 0, "the client that lost the claim leaves the milestones alone");
                assert!(!milestone_done(&second, ms));
                // Next round: the first client fails instead.
                conn.execute("DELETE FROM workspace_setting WHERE key = ?", [RECONCILED_KEY]).unwrap();
            } else {
                tx.rollback().unwrap();
                (changed, second) = waiting.join().unwrap();
                assert_eq!(changed, 1, "a failed first client takes its claim back, so the next one reconciles");
                assert!(milestone_done(&second, ms));
            }
        }
    }

    #[test]
    fn milestones_crud_counts_and_card_links_cascade() {
        let dbh = open_test_db();
        let (_bid, lid) = create_board_with_list(&dbh, "Mile");
        let t1: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "ship it")).unwrap();
        dbh.with_conn(|c| mutate::toggle_done(c, t1)).unwrap(); // done card counts as done

        // Category lifecycle (Unity defaults: "New Milestone Category" / "New Milestone").
        let cat: i64 = dbh.with_conn(|c| mutate::add_milestone_category(c, "Release")).unwrap();
        dbh.with_conn(|c| mutate::update_milestone_category(c, cat, "Shipments", Some("#ff8000"))).unwrap();
        let ms1: i64 = dbh.with_conn(|c| mutate::add_milestone(c, cat, "Alpha")).unwrap();
        let ms2: i64 = dbh.with_conn(|c| mutate::add_milestone(c, cat, "Beta")).unwrap();

        // Links are idempotent; a done card counts as done for the milestone.
        dbh.with_conn(|c| mutate::link_card_to_milestone(c, t1, ms1)).unwrap();
        dbh.with_conn(|c| mutate::link_card_to_milestone(c, t1, ms1)).unwrap();

        let cats = dbh.with_conn(|c| query::load_milestones(c)).unwrap();
        assert_eq!(cats.len(), 1);
        assert_eq!(cats[0].name, "Shipments");
        assert_eq!(cats[0].color.as_deref(), Some("#ff8000"));
        let ms_alpha = cats[0].milestones.iter().find(|m| m.id == ms1).unwrap();
        assert_eq!((ms_alpha.task_count, ms_alpha.done_task_count), (1, 1));
        assert!(ms_alpha.done, "linking only done tasks completes the milestone (task #355)");
        assert!(cats[0].milestones.iter().any(|m| m.id == ms2 && !m.done));

        // Toggle + save round-trip (reload first: save writes every column).
        let done = dbh.with_conn(|c| mutate::toggle_milestone_done(c, ms1)).unwrap();
        assert_eq!(done, false);
        let done = dbh.with_conn(|c| mutate::toggle_milestone_done(c, ms1)).unwrap();
        assert_eq!(done, true);
        let reloaded = dbh.with_conn(|c| query::load_milestones(c)).unwrap();
        let mut updated: taskitty_model::Milestone = reloaded[0].milestones.iter().find(|m| m.id == ms1).unwrap().clone();
        assert!(updated.done); // toggle persisted before the save below
        updated.description = Some("first drop".to_string());
        dbh.with_conn(|c| mutate::save_milestone(c, &updated)).unwrap();
        let again = dbh.with_conn(|c| query::load_milestones(c)).unwrap();
        assert!(again[0].milestones.iter().find(|m| m.id == ms1).unwrap().done);
        assert_eq!(
            again[0].milestones.iter().find(|m| m.id == ms1).unwrap().description.as_deref(),
            Some("first drop")
        );

        // Removing a milestone cascades its card links.
        dbh.with_conn(|c| mutate::remove_milestone(c, ms2)).unwrap();
        assert_eq!(count(&dbh, "milestone"), 1);

        // Unlink, then remove the category (cascade).
        dbh.with_conn(|c| mutate::unlink_card_from_milestone(c, t1, ms1)).unwrap();
        let links: i64 = dbh
            .with_conn(|c| c.query_row("SELECT COUNT(*) FROM card_milestone", [], |r| r.get(0)))
            .unwrap();
        assert_eq!(links, 0);
        dbh.with_conn(|c| mutate::remove_milestone_category(c, cat)).unwrap();
        assert_eq!(count(&dbh, "milestone"), 0);
        assert_eq!(count(&dbh, "milestonecategory"), 0);
    }

    #[test]
    fn calendar_and_report_queries_filter_correctly() {
        use taskitty_model::Task;
        let dbh = open_test_db();
        let (bid, lid) = create_board_with_list(&dbh, "Calendar");

        // t1: due date inside August 2026. t2: start date in July (outside window).
        let t1: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "due-in-aug")).unwrap();
        let t2: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "starts-in-july")).unwrap();
        let mut due = Task { id: t1, list_id: lid, name: "due-in-aug".into(), has_due_date: true, ..Default::default() };
        due.due_datetime = Some("2026-08-15T10:30:00.000Z".to_string());
        dbh.with_conn(|c| mutate::save_task(c, &due)).unwrap();
        let mut start = Task { id: t2, list_id: lid, name: "starts-in-july".into(), has_start_date: true, ..Default::default() };
        start.start_datetime = Some("2026-07-31T08:00:00.000Z".to_string());
        dbh.with_conn(|c| mutate::save_task(c, &start)).unwrap();

        // t3: no start/due at all — only added/done/released stamps inside August.
        let t3: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "stamps-only")).unwrap();
        dbh.with_conn(|c| c.execute(
            "UPDATE card SET added_datetime = '2026-08-05T09:00:00.000Z', done = 1, \
             done_datetime = '2026-08-20T12:00:00.000Z', released = 1, \
             released_datetime = '2026-08-25T15:00:00.000Z' WHERE id = ?",
            rusqlite::params![t3],
        )).unwrap();

        let in_aug = dbh
            .with_conn(|c| query::calendar_tasks(c, "2026-08-01T00:00:00.000Z", "2026-09-01T00:00:00.000Z", &[], &[], &[]))
            .unwrap();
        assert_eq!(in_aug.len(), 2);
        let due_row = in_aug.iter().find(|t| t.id == t1).unwrap();
        assert_eq!(due_row.board_name, "Calendar");
        let stamp_row = in_aug.iter().find(|t| t.id == t3).unwrap();
        assert_eq!(stamp_row.added_datetime.as_deref(), Some("2026-08-05T09:00:00.000Z"));
        assert_eq!(stamp_row.done_datetime.as_deref(), Some("2026-08-20T12:00:00.000Z"));
        assert_eq!(stamp_row.released_datetime.as_deref(), Some("2026-08-25T15:00:00.000Z"));

        let in_july = dbh
            .with_conn(|c| query::calendar_tasks(c, "2026-07-01T00:00:00.000Z", "2026-08-01T00:00:00.000Z", &[], &[], &[]))
            .unwrap();
        assert_eq!(in_july.len(), 1);
        assert_eq!(in_july[0].id, t2);

        // Report rows carry versions + tags for the frontend generator.
        let mut versioned = Task { id: t1, list_id: lid, name: "due-in-aug".into(), done: true, ..Default::default() };
        versioned.done_in_version = Some("v0.2".to_string());
        dbh.with_conn(|c| mutate::save_task(c, &versioned)).unwrap();
        let tag_id: i64 = dbh.with_conn(|c| mutate::create_tag(c, bid, "bug", None)).unwrap();
        dbh.with_conn(|c| mutate::add_tag_to_card(c, t1, tag_id)).unwrap();

        // Milestone links surface on report rows (card 146).
        let cat_id: i64 = dbh.with_conn(|c| mutate::add_milestone_category(c, "Release")).unwrap();
        let ms_id: i64 = dbh.with_conn(|c| mutate::add_milestone(c, cat_id, "v0.2 ship")).unwrap();
        dbh.with_conn(|c| mutate::link_card_to_milestone(c, t1, ms_id)).unwrap();

        let report = dbh.with_conn(|c| query::get_report_tasks(c)).unwrap();
        assert_eq!(report.len(), 3);
        let row = report.iter().find(|r| r.id == t1).unwrap();
        assert_eq!(row.done_in_version.as_deref(), Some("v0.2"));
        assert_eq!(row.tags.len(), 1);
        assert_eq!(row.tags[0].name, "bug");
        assert!(!row.released);
        assert_eq!(row.milestones.len(), 1);
        assert_eq!(row.milestones[0].id, ms_id);
        assert_eq!(row.milestones[0].name, "v0.2 ship");
        // Unlinked cards carry no milestones.
        assert!(report.iter().find(|r| r.id == t3).unwrap().milestones.is_empty());
    }

    #[test]
    fn calendar_tasks_scope_filters_by_board_tag_member() {
        use taskitty_model::Task;
        let dbh = open_test_db();
        let (bid_a, lid_a) = create_board_with_list(&dbh, "Alpha");
        let (bid_b, lid_b) = create_board_with_list(&dbh, "Beta");

        // Two cards due in August 2026: one per board.
        let ta: i64 = dbh.with_conn(|c| mutate::add_task(c, lid_a, "alpha-card")).unwrap();
        let tb: i64 = dbh.with_conn(|c| mutate::add_task(c, lid_b, "beta-card")).unwrap();
        for (id, list) in [(ta, lid_a), (tb, lid_b)] {
            let mut t = Task { id, list_id: list, name: String::new(), has_due_date: true, ..Default::default() };
            t.due_datetime = Some("2026-08-15T10:30:00.000Z".to_string());
            dbh.with_conn(|c| mutate::save_task(c, &t)).unwrap();
        }

        // Tag "bug" (board A) on the alpha card; member M assigned to the beta card.
        let tag_id: i64 = dbh.with_conn(|c| mutate::create_tag(c, bid_a, "bug", None)).unwrap();
        dbh.with_conn(|c| mutate::add_tag_to_card(c, ta, tag_id)).unwrap();
        let member_id: i64 = dbh.with_conn(|c| mutate::create_member(c, "Mia", None)).unwrap();
        dbh.with_conn(|c| mutate::add_member_to_card(c, tb, member_id)).unwrap();

        let aug = |b: &[i64], t: &[i64], m: &[i64]| -> Vec<i64> {
            dbh.with_conn(|c| query::calendar_tasks(c, "2026-08-01T00:00:00.000Z", "2026-09-01T00:00:00.000Z", b, t, m))
                .unwrap().into_iter().map(|r| r.id).collect()
        };

        // No filters → both cards; each single dimension narrows to its card.
        assert_eq!(aug(&[], &[], &[]), vec![ta, tb]);
        assert_eq!(aug(&[bid_a], &[], &[]), vec![ta]);
        assert_eq!(aug(&[bid_b], &[], &[]), vec![tb]);
        assert_eq!(aug(&[], &[tag_id], &[]), vec![ta]);
        assert_eq!(aug(&[], &[], &[member_id]), vec![tb]);

        // Dimensions combine with AND: board B + tag "bug" matches nothing.
        assert!(aug(&[bid_b], &[tag_id], &[]).is_empty());
        // Board A + member M → alpha card is on board A but has no members.
        assert!(aug(&[bid_a], &[], &[member_id]).is_empty());

        // list_all_tags spans boards and skips deleted tags.
        let all = dbh.with_conn(|c| query::list_all_tags(c)).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, tag_id);
        assert_eq!(all[0].board_id, bid_a);
    }

    #[test]
    fn calendar_recurring_occurrences_expand_through_sql() {
        use taskitty_model::Task;
        let dbh = open_test_db();
        let (_bid, lid) = create_board_with_list(&dbh, "Recur");

        // Weekly card anchored on Wed 2026-07-01 (due date), no end date.
        let t1: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "weekly-report")).unwrap();
        let mut weekly = Task { id: t1, list_id: lid, name: "weekly-report".into(), has_due_date: true, repeat: true, repeat_interval: 1, ..Default::default() };
        weekly.due_datetime = Some("2026-07-01T09:30:00.000Z".to_string());
        weekly.repeat_unit = Some("week".into());
        dbh.with_conn(|c| mutate::save_task(c, &weekly)).unwrap();

        // Non-recurring card due in the same window — anchor row only, no occurrences.
        let t2: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "one-off")).unwrap();
        let mut oneoff = Task { id: t2, list_id: lid, name: "one-off".into(), has_due_date: true, ..Default::default() };
        oneoff.due_datetime = Some("2026-07-15T10:00:00.000Z".to_string());
        dbh.with_conn(|c| mutate::save_task(c, &oneoff)).unwrap();

        // July window: both anchor rows plus 4 weekly occurrences (Jul 8/15/22/29;
        // the anchor day itself is skipped). This exercises the recurring_occurrences
        // SQL end to end — a malformed literal here fails at prepare().
        let july = dbh
            .with_conn(|c| query::calendar_tasks(c, "2026-07-01T00:00:00.000Z", "2026-08-01T00:00:00.000Z", &[], &[], &[]))
            .unwrap();
        let occurrences: Vec<&taskitty_model::CalendarTask> = july.iter().filter(|t| t.is_occurrence).collect();
        assert_eq!(occurrences.len(), 4);
        for (i, occ) in occurrences.iter().enumerate() {
            assert_eq!(occ.id, t1);
            let d = [8u32, 15, 22, 29][i];
            let expected = format!("2026-07-{d:02}T09:30:00.000Z");
            assert_eq!(occ.due_datetime.as_deref(), Some(expected.as_str()));
        }
        // Anchor rows are real card rows; the one-off card appears exactly once.
        assert!(july.iter().any(|t| t.id == t1 && !t.is_occurrence));
        assert_eq!(july.iter().filter(|t| t.id == t2).count(), 1);

        // August window: no anchor rows (both anchors are in July), only the four
        // weekly occurrences.
        let aug = dbh
            .with_conn(|c| query::calendar_tasks(c, "2026-08-01T00:00:00.000Z", "2026-09-01T00:00:00.000Z", &[], &[], &[]))
            .unwrap();
        assert_eq!(aug.len(), 4);
        assert!(aug.iter().all(|t| t.is_occurrence && t.id == t1));

        // End-date cutoff is inclusive: ending 2026-07-15 keeps Jul 8 and Jul 15.
        let mut ended = weekly.clone();
        ended.repeat_end_date_time = Some("2026-07-15".to_string());
        dbh.with_conn(|c| mutate::save_task(c, &ended)).unwrap();
        let july2 = dbh
            .with_conn(|c| query::calendar_tasks(c, "2026-07-01T00:00:00.000Z", "2026-08-01T00:00:00.000Z", &[], &[], &[]))
            .unwrap();
        let occ_dates: Vec<String> = july2.iter().filter(|t| t.is_occurrence).map(|t| t.due_datetime.clone().expect("occurrence row carries the anchored due date")).collect();
        assert_eq!(occ_dates, vec!["2026-07-08T09:30:00.000Z", "2026-07-15T09:30:00.000Z"]);

        // Board scope filter excludes the card and all of its occurrences.
        let other_bid: i64 = dbh.with_conn(|c| mutate::create_board(c, "Other", None)).unwrap();
        let scoped = dbh
            .with_conn(|c| query::calendar_tasks(c, "2026-07-01T00:00:00.000Z", "2026-08-01T00:00:00.000Z", &[other_bid], &[], &[]))
            .unwrap();
        assert!(scoped.is_empty());
    }

    #[test]
    fn calendar_milestone_due_dates_appear_as_rows() {
        use taskitty_model::Task;
        let dbh = open_test_db();
        // A card due in August so we can prove scope filters still narrow cards.
        let (bid, lid) = create_board_with_list(&dbh, "Mile");
        let card_id: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "aug-card")).unwrap();
        let mut t = Task { id: card_id, list_id: lid, name: String::new(), has_due_date: true, ..Default::default() };
        t.due_datetime = Some("2026-08-15T10:30:00.000Z".to_string());
        dbh.with_conn(|c| mutate::save_task(c, &t)).unwrap();

        // A milestone due in August inside a named category…
        let cat_id: i64 = dbh.with_conn(|c| mutate::add_milestone_category(c, "Release")).unwrap();
        let ms_id: i64 = dbh.with_conn(|c| mutate::add_milestone(c, cat_id, "Ship v1.0")).unwrap();
        let mut ms = taskitty_model::Milestone { id: ms_id, category_id: cat_id, name: "Ship v1.0".into(), has_due_date: true, ..Default::default() };
        ms.due_datetime = Some("2026-08-20T09:00:00.000Z".to_string());
        dbh.with_conn(|c| mutate::save_milestone(c, &ms)).unwrap();

        // …and one due outside the window (stays out of the August range).
        let ms_out_id: i64 = dbh.with_conn(|c| mutate::add_milestone(c, cat_id, "Ship v2.0")).unwrap();
        let mut ms_out = taskitty_model::Milestone { id: ms_out_id, category_id: cat_id, name: "Ship v2.0".into(), has_due_date: true, ..Default::default() };
        ms_out.due_datetime = Some("2026-09-10T09:00:00.000Z".to_string());
        dbh.with_conn(|c| mutate::save_milestone(c, &ms_out)).unwrap();

        let aug = dbh
            .with_conn(|c| query::calendar_tasks(c, "2026-08-01T00:00:00.000Z", "2026-09-01T00:00:00.000Z", &[], &[], &[]))
            .unwrap();

        // The card row plus exactly one milestone row (the in-range one).
        let ms_rows: Vec<&taskitty_model::CalendarTask> = aug.iter().filter(|t| t.is_milestone).collect();
        assert_eq!(ms_rows.len(), 1);
        let mrow = ms_rows[0];
        assert_eq!(mrow.id, ms_id);
        assert_eq!(mrow.name, "Ship v1.0");
        assert_eq!(mrow.board_name, "Release"); // category name stands in as the home label
        assert!(mrow.list_name.is_empty());
        assert_eq!(mrow.due_datetime.as_deref(), Some("2026-08-20T09:00:00.000Z"));
        assert!(!mrow.has_start_date && !mrow.done);

        // Milestones are workspace-level (task 84): card scope filters narrow the
        // card rows but never hide a milestone deadline.
        let scoped = dbh
            .with_conn(|c| query::calendar_tasks(c, "2026-08-01T00:00:00.000Z", "2026-09-01T00:00:00.000Z", &[bid], &[], &[]))
            .unwrap();
        assert_eq!(scoped.iter().filter(|t| !t.is_milestone).count(), 1); // the card on that board
        assert_eq!(scoped.iter().filter(|t| t.is_milestone).count(), 1);   // milestone still visible

        // A window with no due dates returns nothing.
        let empty = dbh
            .with_conn(|c| query::calendar_tasks(c, "2026-07-01T00:00:00.000Z", "2026-08-01T00:00:00.000Z", &[], &[], &[]))
            .unwrap();
        assert!(empty.is_empty());
    }

    #[test]
    fn report_done_message_follows_completion_note_convention() {
        let dbh = open_test_db();
        let (_bid, lid) = create_board_with_list(&dbh, "Notes");

        // t1 (UI flow): note written after done — the post-done comment wins.
        let t1: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "post-done note")).unwrap();
        dbh.with_conn(|c| c.execute(
            "UPDATE card SET done = 1, done_datetime = '2026-08-20T12:00:00.000Z' WHERE id = ?",
            rusqlite::params![t1],
        )).unwrap();
        dbh.with_conn(|c| c.execute(
            "INSERT INTO comment (card_id, message, added_datetime) VALUES (?, 'early progress', '2026-08-19T10:00:00.000Z')",
            rusqlite::params![t1],
        )).unwrap();
        dbh.with_conn(|c| c.execute(
            "INSERT INTO comment (card_id, message, added_datetime) VALUES (?, 'post-done note', '2026-08-20T12:05:00.000Z')",
            rusqlite::params![t1],
        )).unwrap();

        // t2 (API/CLI flow): reflection written just before `done` — the fallback
        // must pick the latest pre-done comment, not the older progress note.
        let t2: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "pre-done note")).unwrap();
        dbh.with_conn(|c| c.execute(
            "UPDATE card SET done = 1, done_datetime = '2026-08-21T09:00:00.000Z' WHERE id = ?",
            rusqlite::params![t2],
        )).unwrap();
        dbh.with_conn(|c| c.execute(
            "INSERT INTO comment (card_id, message, added_datetime) VALUES (?, 'work started', '2026-08-20T08:00:00.000Z')",
            rusqlite::params![t2],
        )).unwrap();
        dbh.with_conn(|c| c.execute(
            "INSERT INTO comment (card_id, message, added_datetime) VALUES (?, 'reflection note', '2026-08-21T08:59:30.000Z')",
            rusqlite::params![t2],
        )).unwrap();

        // t3: never marked done — comments exist but no completion note.
        let t3: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "never done")).unwrap();
        dbh.with_conn(|c| c.execute(
            "INSERT INTO comment (card_id, message, added_datetime) VALUES (?, 'just a comment', '2026-08-21T09:30:00.000Z')",
            rusqlite::params![t3],
        )).unwrap();

        let report = dbh.with_conn(|c| query::get_report_tasks(c)).unwrap();
        assert_eq!(report.iter().find(|r| r.id == t1).unwrap().done_message.as_deref(), Some("post-done note"));
        assert_eq!(report.iter().find(|r| r.id == t2).unwrap().done_message.as_deref(), Some("reflection note"));
        assert_eq!(report.iter().find(|r| r.id == t3).unwrap().done_message, None);
    }

    #[test]
    fn attachments_store_append_and_remove() {
        let dbh = open_test_db();
        let (_bid, lid) = create_board_with_list(&dbh, "Attach");
        let tid: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "with file")).unwrap();

        // Upload stores the bytes and links them to the card.
        let png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3];
        let a1: i64 = dbh.with_conn(|c| mutate::add_attachment(c, tid, "pic.png", &png)).unwrap();
        let list = dbh.with_conn(|c| query::card_attachments(c, tid)).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, a1);
        assert_eq!(list[0].name, "pic.png");
        assert_eq!(list[0].file.as_deref(), Some(png.as_slice()));
        let mut details = list[0].clone();
        details.description = Some("Preview image".into());
        details.file_path = "Assets/Preview.png".into();
        details.is_absolute_path = false;
        details.asset_guid = "guid-preview".into();
        details.link = Some("https://example.invalid/preview".into());
        dbh.with_conn(|c| mutate::save_attachment_metadata(c, &details)).unwrap();
        let saved = dbh.with_conn(|c| query::card_attachments(c, tid)).unwrap().remove(0);
        assert_eq!(saved.description.as_deref(), Some("Preview image"));
        assert_eq!(saved.file_path, "Assets/Preview.png");
        assert!(!saved.is_absolute_path);
        assert_eq!(saved.asset_guid, "guid-preview");
        assert_eq!(saved.link.as_deref(), Some("https://example.invalid/preview"));
        dbh.with_conn(|c| mutate::set_card_cover(c, tid, Some(a1))).unwrap();
        assert_eq!(dbh.with_conn(|c| query::card_cover(c, tid)).unwrap().map(|cover| cover.id), Some(a1));

        // A card may carry several attachments (card 122): a second upload
        // accumulates instead of replacing the first.
        let pdf = vec![0x25, 0x50, 0x44, 0x46, 0x2D];
        let a2: i64 = dbh.with_conn(|c| mutate::add_attachment(c, tid, "doc.pdf", &pdf)).unwrap();
        assert_ne!(a1, a2);
        let list = dbh.with_conn(|c| query::card_attachments(c, tid)).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, a1); // insertion order
        assert_eq!(list[1].name, "doc.pdf");
        // The cover survives an additional upload.
        assert_eq!(dbh.with_conn(|c| query::card_cover(c, tid)).unwrap().map(|cover| cover.id), Some(a1));
        assert_eq!(count(&dbh, "attachment"), 2);

        // Removing one attachment leaves the rest on the card.
        dbh.with_conn(|c| mutate::remove_attachment(c, a2)).unwrap();
        let list = dbh.with_conn(|c| query::card_attachments(c, tid)).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, a1);
        assert_eq!(count(&dbh, "attachment"), 1);

        dbh.with_conn(|c| mutate::remove_attachment(c, a1)).unwrap();
        let list = dbh.with_conn(|c| query::card_attachments(c, tid)).unwrap();
        assert!(list.is_empty());
        assert_eq!(count(&dbh, "attachment"), 0);

        // Attaching to a missing card is rejected.
        assert!(dbh.with_conn(|c| mutate::add_attachment(c, 9999, "x", &[1])).is_err());
    }

    #[test]
    fn image_attachments_become_covers_by_default() {
        let dbh = open_test_db();
        let (_bid, lid) = create_board_with_list(&dbh, "CoverDefault");
        let tid: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "cover default")).unwrap();

        // Non-image uploads leave the cover untouched (card 213).
        let pdf = vec![0x25, 0x50, 0x44, 0x46, 0x2D];
        let a1: i64 = dbh.with_conn(|c| mutate::add_attachment_with_default_cover(c, tid, "doc.pdf", &pdf)).unwrap();
        assert_eq!(dbh.with_conn(|c| query::card_cover(c, tid)).unwrap(), None);

        // Image uploads become the cover by default.
        let png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3];
        let a2: i64 = dbh.with_conn(|c| mutate::add_attachment_with_default_cover(c, tid, "pic.png", &png)).unwrap();
        assert_eq!(dbh.with_conn(|c| query::card_cover(c, tid)).unwrap().map(|cover| cover.id), Some(a2));

        // A newer image replaces the previous default cover.
        let jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 1];
        let a3: i64 = dbh.with_conn(|c| mutate::add_attachment_with_default_cover(c, tid, "shot.jpg", &jpeg)).unwrap();
        assert_eq!(dbh.with_conn(|c| query::card_cover(c, tid)).unwrap().map(|cover| cover.id), Some(a3));

        // A later non-image upload keeps the current cover.
        let a4: i64 = dbh.with_conn(|c| mutate::add_attachment_with_default_cover(c, tid, "notes.txt", b"hello")).unwrap();
        assert_eq!(dbh.with_conn(|c| query::card_cover(c, tid)).unwrap().map(|cover| cover.id), Some(a3));

        // All four attachments stay on the card in insertion order.
        let list = dbh.with_conn(|c| query::card_attachments(c, tid)).unwrap();
        assert_eq!(list.iter().map(|a| a.id).collect::<Vec<_>>(), vec![a1, a2, a3, a4]);
    }

    #[test]
    fn media_library_lists_uploads_and_removes_unlinked_images() {
        let dbh = open_test_db();
        let (_bid, lid) = create_board_with_list(&dbh, "Media");
        let tid: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "uses a cover")).unwrap();

        // Unlinked image rows are the media library (card 71); newest first.
        let png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3];
        let jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 9, 9];
        let m1: i64 = dbh.with_conn(|c| mutate::add_media_item(c, "cover-a.png", &png)).unwrap();
        let m2: i64 = dbh.with_conn(|c| mutate::add_media_item(c, "cover-b.jpg", &jpeg)).unwrap();
        assert_ne!(m1, m2);
        let lib = dbh.with_conn(|c| query::media_library(c)).unwrap();
        assert_eq!(lib.len(), 2);
        assert_eq!(lib[0].id, m2); // newest first
        assert_eq!(lib[0].name, "cover-b.jpg");
        assert_eq!(lib[1].size_bytes, png.len() as i64);

        // media_bytes returns the stored payload for previews / inline publishing.
        let (name, bytes) = dbh.with_conn(|c| query::media_bytes(c, m1)).unwrap().expect("library item readable");
        assert_eq!(name, "cover-a.png");
        assert_eq!(bytes, png);

        // Card- and comment-linked attachments stay out of the library.
        let linked: i64 = dbh.with_conn(|c| mutate::add_attachment(c, tid, "card-cover.png", &png)).unwrap();
        let cid: i64 = dbh.with_conn(|c| mutate::add_comment(c, tid, "note")).unwrap();
        let comment_linked: i64 = dbh.with_conn(|c| mutate::add_comment_attachment(c, cid, "shot.png", &jpeg)).unwrap();
        let lib_ids: Vec<i64> = dbh.with_conn(|c| query::media_library(c)).unwrap().into_iter().map(|m| m.id).collect();
        assert!(!lib_ids.contains(&linked));
        assert!(!lib_ids.contains(&comment_linked));

        // Non-image unlinked rows are filtered out of the library.
        let pdf: i64 = dbh.with_conn(|c| mutate::add_media_item(c, "doc.pdf", &[0x25, 0x50, 0x44, 0x46])).unwrap();
        assert!(dbh.with_conn(|c| query::media_library(c)).unwrap().iter().all(|m| m.id != pdf));
        assert_eq!(dbh.with_conn(|c| query::media_bytes(c, pdf)).unwrap(), None);

        // Deletion removes library items; linked rows are refused as a no-op.
        assert!(dbh.with_conn(|c| mutate::remove_media_item(c, m1)).unwrap());
        assert!(!dbh.with_conn(|c| mutate::remove_media_item(c, linked)).unwrap());
        assert!(!dbh.with_conn(|c| mutate::remove_media_item(c, 9999)).unwrap());
        let lib_ids: Vec<i64> = dbh.with_conn(|c| query::media_library(c)).unwrap().into_iter().map(|m| m.id).collect();
        assert!(!lib_ids.contains(&m1));
        assert!(lib_ids.contains(&m2));
    }

    #[test]
    fn comment_attachments_store_list_and_remove() {
        let dbh = open_test_db();
        let (_bid, lid) = create_board_with_list(&dbh, "CommentAttach");
        let tid: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "with comment file")).unwrap();
        let cid: i64 = dbh.with_conn(|c| mutate::add_comment(c, tid, "review note")).unwrap();

        // Upload stores the bytes and links them to the comment.
        let png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3];
        let a1: i64 = dbh.with_conn(|c| mutate::add_comment_attachment(c, cid, "capture.png", &png)).unwrap();
        let list = dbh.with_conn(|c| query::task_comment_attachments(c, tid)).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].0, cid);
        assert_eq!(list[0].1.id, a1);
        assert_eq!(list[0].1.name, "capture.png");
        assert_eq!(list[0].1.file.as_deref(), Some(png.as_slice()));

        // A second comment's attachment accumulates; both rows come back keyed by comment.
        let cid2: i64 = dbh.with_conn(|c| mutate::add_comment(c, tid, "second note")).unwrap();
        let pdf = vec![0x25, 0x50, 0x44, 0x46, 0x2D];
        let a2: i64 = dbh.with_conn(|c| mutate::add_comment_attachment(c, cid2, "spec.pdf", &pdf)).unwrap();
        assert_ne!(a1, a2);
        let list = dbh.with_conn(|c| query::task_comment_attachments(c, tid)).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list.iter().filter(|(comment_id, _)| *comment_id == cid).count(), 1);
        assert_eq!(list.iter().filter(|(comment_id, _)| *comment_id == cid2).count(), 1);

        // Card and comment attachments live in separate link tables.
        let card_file: i64 = dbh.with_conn(|c| mutate::add_attachment(c, tid, "card.png", &png)).unwrap();
        assert_ne!(a1, card_file);
        assert_eq!(dbh.with_conn(|c| query::task_comment_attachments(c, tid)).unwrap().len(), 2);
        assert_eq!(dbh.with_conn(|c| query::card_attachments(c, tid)).unwrap().len(), 1);

        // Removing one attachment clears its comment link; the other stays.
        dbh.with_conn(|c| mutate::remove_attachment(c, a2)).unwrap();
        let list = dbh.with_conn(|c| query::task_comment_attachments(c, tid)).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].0, cid);
        assert_eq!(count(&dbh, "attachment"), 2); // a1 + card_file

        dbh.with_conn(|c| mutate::remove_attachment(c, a1)).unwrap();
        assert!(dbh.with_conn(|c| query::task_comment_attachments(c, tid)).unwrap().is_empty());

        // Attaching to a missing comment is rejected.
        assert!(dbh.with_conn(|c| mutate::add_comment_attachment(c, 9999, "x", &[1])).is_err());
    }

    #[test]
    fn workflow_flags_toggle_and_auto_move() {
        let dbh = open_test_db();
        let (bid, lid) = create_board_with_list(&dbh, "Flow");
        let target: i64 = dbh.with_conn(|c| mutate::add_list(c, bid, "In progress")).unwrap();

        // Enable the board's auto-move rule for "doing".
        dbh.with_conn(|c| {
            c.execute(
                "UPDATE board SET moveCardOnMarkDoing = 1, moveCardOnMarkDoingToListId = ? WHERE id = ?",
                params![target, bid],
            )
        }).unwrap();

        let tid: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "flip me")).unwrap();

        // Doing on -> card moves to the end of the target list.
        assert!(dbh.with_conn(|c| mutate::toggle_card_flag(c, tid, mutate::CardFlag::Doing)).unwrap());
        let in_progress = load(&dbh, bid).lists.into_iter().find(|l| l.id == target).unwrap();
        assert_eq!(in_progress.tasks.len(), 1);
        assert_eq!(in_progress.tasks[0].id, tid);

        // Doing off -> stays (rules only fire when a flag turns on).
        assert!(!dbh.with_conn(|c| mutate::toggle_card_flag(c, tid, mutate::CardFlag::Doing)).unwrap());
        let in_progress = load(&dbh, bid).lists.into_iter().find(|l| l.id == target).unwrap();
        assert_eq!(in_progress.tasks.len(), 1);

        // On-hold rule is not enabled -> no move.
        assert!(dbh.with_conn(|c| mutate::toggle_card_flag(c, tid, mutate::CardFlag::OnHold)).unwrap());
        let in_progress = load(&dbh, bid).lists.into_iter().find(|l| l.id == target).unwrap();
        assert_eq!(in_progress.tasks.len(), 1);

        // Done keeps stamping done_datetime through the shared path.
        assert!(dbh.with_conn(|c| mutate::toggle_done(c, tid)).unwrap());

        // Released is a separate workflow state with its own timestamp.
        assert!(dbh.with_conn(|c| mutate::toggle_released(c, tid)).unwrap());
        let released_task = load(&dbh, bid).lists.into_iter().flat_map(|l| l.tasks).find(|t| t.id == tid).unwrap();
        assert!(released_task.released);
        assert!(released_task.released_datetime.is_some());
        assert!(!dbh.with_conn(|c| mutate::toggle_released(c, tid)).unwrap());
    }

    #[test]
    fn release_done_tasks_stamps_date_and_version() {
        let dbh = open_test_db();
        let (bid, lid) = create_board_with_list(&dbh, "Release");
        let (other_bid, other_lid) = create_board_with_list(&dbh, "Other");
        let done_a: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "done a")).unwrap();
        let done_b: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "done b")).unwrap();
        let open: i64 = dbh.with_conn(|c| mutate::add_task(c, lid, "still open")).unwrap();
        let elsewhere: i64 = dbh.with_conn(|c| mutate::add_task(c, other_lid, "other board")).unwrap();
        for id in [done_a, done_b, elsewhere] { assert!(dbh.with_conn(|c| mutate::toggle_done(c, id)).unwrap()); }

        // The workspace version can be set outright: MAJOR.MINOR.PATCH, optionally with a build stamp
        // (yyyymmddHHMMss), which a bump drops. Anything else is refused.
        assert_eq!(dbh.with_conn(|c| mutate::set_workspace_version(c, "0.11.0.20261208013000")).unwrap(), "0.11.0.20261208013000");
        assert_eq!(dbh.with_conn(|c| mutate::bump_workspace_version(c, "patch")).unwrap(), "0.11.1");
        for bad in ["v1", "0.9", "0.9.0.123", "0.9.0.2026120801300a", "0.9.0.20261208013000.1", "0..0"] {
            assert!(dbh.with_conn(|c| mutate::set_workspace_version(c, bad)).is_err(), "{bad} should be refused");
        }
        assert_eq!(dbh.with_conn(|c| mutate::set_workspace_version(c, "0.9.0")).unwrap(), "0.9.0");
        assert!(dbh.with_conn(|c| mutate::set_workspace_version(c, "v1")).is_err());
        assert_eq!(dbh.with_conn(|c| query::workspace_version(c)).unwrap(), "0.9.0");

        // A dry run reports without writing.
        let (_, _, preview) = dbh.with_conn(|c| mutate::release_done_tasks(c, Some(bid), None, None, None, true)).unwrap();
        assert_eq!(preview.iter().map(|t| t.id).collect::<Vec<_>>(), vec![done_a, done_b]);
        assert!(!load(&dbh, bid).lists.into_iter().flat_map(|l| l.tasks).any(|t| t.released));

        // One board's done tasks: version from the workspace, the given date.
        let (version, when, released) = dbh.with_conn(|c| mutate::release_done_tasks(c, Some(bid), None, None, Some("2026-11-07T01:00:00.000Z"), false)).unwrap();
        assert_eq!((version.as_str(), when.as_str(), released.len()), ("0.9.0", "2026-11-07T01:00:00.000Z", 2));
        let tasks: Vec<_> = load(&dbh, bid).lists.into_iter().flat_map(|l| l.tasks).collect();
        for task in &tasks {
            if task.id == open { assert!(!task.released); continue; }
            assert!(task.released);
            assert_eq!(task.released_in_version.as_deref(), Some("0.9.0"));
            assert_eq!(task.released_datetime.as_deref(), Some("2026-11-07T01:00:00.000Z"));
        }
        // Already released tasks are left alone; the other board is untouched until asked.
        let (_, _, again) = dbh.with_conn(|c| mutate::release_done_tasks(c, Some(bid), None, None, None, false)).unwrap();
        assert!(again.is_empty());
        let other = load(&dbh, other_bid).lists.into_iter().flat_map(|l| l.tasks).find(|t| t.id == elsewhere).unwrap();
        assert!(!other.released);
        // An explicit version wins; a bad one is refused.
        assert!(dbh.with_conn(|c| mutate::release_done_tasks(c, None, None, Some("nope"), None, false)).is_err());
        let (version, _, released) = dbh.with_conn(|c| mutate::release_done_tasks(c, None, Some(&[elsewhere]), Some("1.0.0"), None, false)).unwrap();
        assert_eq!((version.as_str(), released.len()), ("1.0.0", 1));
    }

    #[test]
    fn notes_create_update_list_and_remove() {
        let dbh = open_test_db();
        let id = dbh.with_conn(|c| mutate::create_note(c, "Idea", Some("First draft"))).unwrap();
        let notes = dbh.with_conn(|c| query::list_notes(c)).unwrap();
        assert_eq!(notes, vec![Note { id, title: "Idea".into(), content: Some("First draft".into()) }]);
        dbh.with_conn(|c| mutate::save_note(c, id, "Refined idea", None)).unwrap();
        let notes = dbh.with_conn(|c| query::list_notes(c)).unwrap();
        assert_eq!(notes[0].title, "Refined idea");
        assert_eq!(notes[0].content, None);
        dbh.with_conn(|c| mutate::remove_note(c, id)).unwrap();
        assert!(dbh.with_conn(|c| query::list_notes(c)).unwrap().is_empty());
    }

    #[test]
    fn profile_author_is_used_only_while_the_member_exists() {
        let dbh = open_test_db();
        let member: i64 = dbh.with_conn(|c| { c.execute("INSERT INTO member (name) VALUES ('Rainer')", [])?; Ok::<i64, rusqlite::Error>(c.last_insert_rowid()) }).unwrap();
        dbh.with_conn(|c| {
            assert_eq!(super::existing_member(c, Some(member)), Some(member));
            assert_eq!(super::existing_member(c, Some(member + 99)), None, "stale profile id");
            assert_eq!(super::existing_member(c, None), None);
            Ok::<(), rusqlite::Error>(())
        }).unwrap();
    }

    #[test]
    fn mindmap_thoughts_create_update_list_and_remove() {
        let dbh = open_test_db();

        // The table exists on a fresh workspace and starts empty — the UI seeds
        // demo content through create_mindmap_thought on first load.
        dbh.with_conn(|c| c.query_row("SELECT COUNT(*) FROM mindmap_thought", [], |r| r.get::<_, i64>(0))).expect("table exists");
        assert!(dbh.with_conn(|c| query::list_mindmap_thoughts(c)).unwrap().is_empty());

        let id = dbh.with_conn(|c| mutate::create_mindmap_thought(c, "Central idea", Some("Start collecting thoughts here."), 42.0, 84.0)).unwrap();
        let second = dbh.with_conn(|c| mutate::create_mindmap_thought(c, "Side branch", None, 168.0, 84.0)).unwrap();

        // Creation order is preserved (rowid ASC), unlike notes which list newest first.
        let thoughts = dbh.with_conn(|c| query::list_mindmap_thoughts(c)).unwrap();
        assert_eq!(thoughts.len(), 2);
        assert_eq!(thoughts[0].id, id);
        assert_eq!(thoughts[1], MindMapThought { id: second, title: "Side branch".into(), body: None, parent_id: None, x: 168.0, y: 84.0 });

        dbh.with_conn(|c| mutate::save_mindmap_thought(c, id, "Refined idea", Some("Sharper."), Some(second), 96.0, 128.0)).unwrap();
        let updated = &dbh.with_conn(|c| query::list_mindmap_thoughts(c)).unwrap()[0];
        assert_eq!(updated.title, "Refined idea");
        assert_eq!(updated.body.as_deref(), Some("Sharper."));
        assert_eq!(updated.parent_id, Some(second));

        dbh.with_conn(|c| mutate::remove_mindmap_thought(c, id)).unwrap();
        let remaining = dbh.with_conn(|c| query::list_mindmap_thoughts(c)).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, second);
    }

    #[test]
    fn flow_chart_save_load_and_upsert() {
        let dbh = open_test_db();

        // The table exists on a fresh workspace and starts empty — the UI shows
        // the demo document until the user saves (card 64).
        dbh.with_conn(|c| c.query_row("SELECT COUNT(*) FROM flow_chart", [], |r| r.get::<_, i64>(0))).expect("table exists");
        assert!(dbh.with_conn(|c| query::load_flow_chart(c)).unwrap().is_none());

        let payload = r#"{"nodes":[],"edges":[],"groups":[]}"#;
        let id = dbh.with_conn(|c| mutate::save_flow_chart(c, "Product delivery architecture", Some(payload))).unwrap();
        assert_eq!(id, 1);
        let doc = dbh.with_conn(|c| query::load_flow_chart(c)).unwrap().expect("saved document must load");
        assert_eq!(doc.title, "Product delivery architecture");
        assert_eq!(doc.document.as_deref(), Some(payload));

        // Saving again updates the single row instead of adding a second one.
        dbh.with_conn(|c| mutate::save_flow_chart(c, "Renamed diagram", None)).unwrap();
        let rows: i64 = dbh.with_conn(|c| c.query_row("SELECT COUNT(*) FROM flow_chart", [], |r| r.get(0))).unwrap();
        assert_eq!(rows, 1);
        let doc = dbh.with_conn(|c| query::load_flow_chart(c)).unwrap().expect("updated document must load");
        assert_eq!(doc.id, 1);
        assert_eq!(doc.title, "Renamed diagram");
        assert_eq!(doc.document, None);
    }

    #[test]
    fn flow_chart_document_from_a_draft_loads_back_as_the_views_payload() {
        // What the automation API stores (model crate FlowDraft::finish) must
        // come back through load_flow_chart in the exact shape the view parses.
        let dbh = open_test_db();
        let draft: taskitty_model::flowchart_doc::FlowDraft = serde_json::from_str(r#"{"nodes":[{"id":1,"title":"Play"},{"id":2,"title":"Unlock"}],"edges":[{"from":1,"to":2}]}"#).unwrap();
        let finished = draft.finish().unwrap();
        let raw = serde_json::to_string(&finished.payload).unwrap();
        dbh.with_conn(|c| mutate::save_flow_chart(c, "Unlocks", Some(&raw))).unwrap();
        let doc = dbh.with_conn(|c| query::load_flow_chart(c)).unwrap().expect("saved document must load");
        let payload: taskitty_model::flowchart_doc::FlowPayload = serde_json::from_str(doc.document.as_deref().unwrap()).unwrap();
        assert_eq!(payload, finished.payload);
        assert!(payload.nodes[1].x > payload.nodes[0].x, "the edge target is laid out to the right of its source");
    }
}

#[cfg(test)]
mod api_process_tests {
    //! Lifecycle coverage for the settings-overlay server management: spawn,
    //! idempotent start and stop — against a real `taskitty-api` binary on an
    //! ephemeral port so it never touches the user's 38473 server or pid file.

    use super::*;

    fn find_api_binary() -> Option<std::path::PathBuf> {
        let name = if cfg!(windows) { "taskitty-api.exe" } else { "taskitty-api" };
        let candidate = std::env::current_exe().ok()?.parent()?.join(name);
        (candidate.is_file()).then_some(candidate)
    }

    fn free_port() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind an ephemeral port");
        listener.local_addr().unwrap().port()
    }

    #[test]
    fn start_stop_lifecycle_on_free_port() {
        let Some(exe) = find_api_binary() else {
            eprintln!("skipping api lifecycle test: taskitty-api binary not built next to the test exe");
            return;
        };
        let port = free_port();
        let dir = std::env::temp_dir().join(format!("taskitty-api-test-{}-{port}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (pid_file, log_file) = (dir.join("api.pid"), dir.join("server.log"));

        // Fresh start: running with a recorded pid and the expected URL.
        let started = api_process_start(&exe, port, &pid_file, &log_file).expect("start server");
        assert!(started.running);
        assert!(started.pid.is_some());
        assert_eq!(started.url, format!("http://127.0.0.1:{port}"));

        // Idempotent start: same state, no second process.
        let again = api_process_start(&exe, port, &pid_file, &log_file).expect("idempotent start");
        assert!(again.running);
        assert_eq!(again.pid, started.pid);

        // Stop: port freed and pid file cleaned up; stopping again is a no-op.
        let stopped = api_process_stop(port, &pid_file).expect("stop server");
        assert!(!stopped.running);
        assert!(!pid_file.exists());
        assert!(!api_process_stop(port, &pid_file).unwrap().running);

        // Status on the now-dead port reports not running (and clears nothing new).
        let _ = std::fs::remove_dir_all(&dir);
    }
}
