//! Agent context: what every LLM agent should read before working.
//!
//! - `USER.md`: who the user is and how they like to work (all projects).
//! - `SOUL.md`: how the agent should behave and sound (all projects).
//! - A project system prompt stored in the workspace database, so it travels
//!   with the workspace (shared online/PostgreSQL workspaces included).
//!
//! The two global files live in `<data dir>/agent-context/` as plain Markdown
//! so agents without MCP access can read them directly. The desktop app asks
//! the user a few questions on first start to seed them; afterwards the user
//! edits them in Settings or asks the configured LLM to merge new notes in.

use crate::sql::{params, Connection, Error};
use serde::Serialize;
use std::path::PathBuf;

/// Workspace-setting key holding the project-specific system prompt.
pub const PROJECT_PROMPT_KEY: &str = "agent_system_prompt";
/// Upper bound for each document; keeps prompts and IPC payloads sane.
pub const MAX_DOCUMENT_BYTES: usize = 64 * 1024;
const USER_FILE: &str = "USER.md";
const SOUL_FILE: &str = "SOUL.md";
const ONBOARDING_FILE: &str = "onboarding-done";

/// Which document a note or edit targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    User,
    Soul,
    Project,
}

impl Target {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "user" => Ok(Self::User),
            "soul" => Ok(Self::Soul),
            "project" => Ok(Self::Project),
            _ => Err("target must be user, soul or project".into()),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::User => "USER.md (who the user is, preferences, how they work)",
            Self::Soul => "SOUL.md (the agent's personality, tone and working principles)",
            Self::Project => "the project system prompt (rules and context for this one project)",
        }
    }
}

/// Everything the GUI and the API need in one snapshot.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentContext {
    pub user_md: String,
    pub soul_md: String,
    pub project_prompt: String,
    pub user_path: String,
    pub soul_path: String,
    pub onboarding_done: bool,
}

pub fn context_dir() -> PathBuf {
    crate::workspace::data_dir().join("agent-context")
}

fn global_path(target: Target) -> PathBuf {
    context_dir().join(match target {
        Target::User => USER_FILE,
        _ => SOUL_FILE,
    })
}

fn read_global(target: Target) -> String {
    std::fs::read_to_string(global_path(target)).unwrap_or_default()
}

fn check_size(text: &str) -> Result<(), String> {
    if text.len() > MAX_DOCUMENT_BYTES {
        Err(format!("text is longer than {} KB", MAX_DOCUMENT_BYTES / 1024))
    } else {
        Ok(())
    }
}

fn write_global(target: Target, text: &str) -> Result<(), String> {
    check_size(text)?;
    std::fs::create_dir_all(context_dir())
        .map_err(|error| format!("could not create the agent context folder: {error}"))?;
    let path = global_path(target);
    std::fs::write(&path, normalized(text))
        .map_err(|error| format!("could not write {}: {error}", path.display()))
}

fn normalized(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() { String::new() } else { format!("{trimmed}\n") }
}

pub fn onboarding_done() -> bool {
    context_dir().join(ONBOARDING_FILE).exists()
}

pub fn mark_onboarding_done() -> Result<(), String> {
    std::fs::create_dir_all(context_dir())
        .map_err(|error| format!("could not create the agent context folder: {error}"))?;
    std::fs::write(context_dir().join(ONBOARDING_FILE), "1\n")
        .map_err(|error| format!("could not save onboarding state: {error}"))
}

pub fn project_prompt(conn: &Connection) -> Result<String, Error> {
    let value: Option<String> = conn
        .query_row("SELECT value FROM workspace_setting WHERE key = ?1", params![PROJECT_PROMPT_KEY], |row| row.get(0))
        .ok();
    Ok(value.unwrap_or_default())
}

pub fn set_project_prompt(conn: &Connection, prompt: &str) -> Result<(), Error> {
    conn.execute(
        "INSERT INTO workspace_setting (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![PROJECT_PROMPT_KEY, normalized(prompt)],
    )
    .map(|_| ())
}

/// Snapshot for the open workspace connection.
pub fn load(conn: &Connection) -> Result<AgentContext, Error> {
    Ok(AgentContext {
        user_md: read_global(Target::User),
        soul_md: read_global(Target::Soul),
        project_prompt: project_prompt(conn)?,
        user_path: global_path(Target::User).display().to_string(),
        soul_path: global_path(Target::Soul).display().to_string(),
        onboarding_done: onboarding_done(),
    })
}

/// One Markdown document an agent reads before starting work. Order matters:
/// SOUL sets behaviour, USER the person, the project prompt the local rules
/// (and wins where they conflict, since it is the most specific).
pub fn combined_markdown(context: &AgentContext) -> String {
    let section = |title: &str, body: &str, empty: &str| {
        let body = body.trim();
        format!("## {title}\n\n{}\n", if body.is_empty() { empty } else { body })
    };
    format!(
        "# Agent context\n\nRead and follow this before doing anything else. Where sections conflict, the project system prompt wins, then USER.md, then SOUL.md.\n\n{}\n{}\n{}",
        section("SOUL.md", &context.soul_md, "_Not written yet._"),
        section("USER.md", &context.user_md, "_Not written yet._"),
        section("Project system prompt", &context.project_prompt, "_No project-specific prompt for this workspace._"),
    )
}

/// Saves all three documents at once (the GUI editor and the onboarding).
pub fn save(conn: &Connection, user_md: &str, soul_md: &str, project: &str) -> Result<(), String> {
    check_size(project)?;
    write_global(Target::User, user_md)?;
    write_global(Target::Soul, soul_md)?;
    set_project_prompt(conn, project).map_err(|error| error.to_string())
}

/// Appends a note as a bullet under a "## Notes" heading. Used when no LLM is
/// configured, so "remember this" always works offline.
pub fn append_note(document: &str, note: &str) -> String {
    let note = note.trim().replace('\n', " ");
    let mut out = document.trim_end().to_string();
    if !out.lines().any(|line| line.trim() == "## Notes") {
        if !out.is_empty() { out.push_str("\n\n"); }
        out.push_str("## Notes\n");
    }
    out.push_str(&format!("\n- {note}"));
    out.push('\n');
    out
}

/// How an agent's edit lands (the API's update and the MCP tool `taskitty_update_agent_context`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateMode {
    /// The given text becomes the whole document (a rewrite).
    Replace,
    /// The given text is added as a bullet under "## Notes" (`append_note`).
    Append,
}

impl UpdateMode {
    pub fn parse(value: Option<&str>) -> Result<Self, String> {
        match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            None | Some("") | Some("replace") => Ok(Self::Replace),
            Some("append") => Ok(Self::Append),
            _ => Err("mode must be replace or append".into()),
        }
    }
}

/// Writes one document, rewritten whole or with a note appended, and returns
/// what it holds now. USER.md and SOUL.md are the global files; the project
/// prompt goes into this workspace's database.
pub fn update(conn: &Connection, target: Target, mode: UpdateMode, text: &str) -> Result<String, String> {
    let next = match mode {
        UpdateMode::Replace => normalized(text),
        UpdateMode::Append => {
            if text.trim().is_empty() { return Err("the note is empty".into()); }
            append_note(&current_text(conn, target)?, text)
        }
    };
    check_size(&next)?;
    match target {
        Target::Project => set_project_prompt(conn, &next).map_err(|error| error.to_string())?,
        global => write_global(global, &next)?,
    }
    current_text(conn, target)
}

fn current_text(conn: &Connection, target: Target) -> Result<String, String> {
    match target {
        Target::Project => project_prompt(conn).map_err(|error| error.to_string()),
        other => Ok(read_global(other)),
    }
}

/// Returns the merged document for review; nothing is saved here. The GUI
/// shows the result in the editor and the user saves it.
pub async fn merge_note(current: String, target: Target, note: String) -> Result<(String, bool), String> {
    let note = note.trim().to_string();
    if note.is_empty() {
        return Err("write what should be remembered first".into());
    }
    check_size(&note)?;
    if !crate::llm::has_llm_provider() {
        return Ok((append_note(&current, &note), false));
    }
    let system = format!(
        "You maintain {}. Merge the user's new note into the existing Markdown document. Keep everything that is still true, remove duplicates, update facts the note corrects, keep it short and well organized with headings and bullet points. Return only the complete updated Markdown document, no commentary and no code fences.",
        target.label()
    );
    let user = format!("Existing document:\n<<<\n{current}\n>>>\n\nNew note to remember:\n<<<\n{note}\n>>>");
    let merged = crate::llm::complete_text(&system, &user).await?;
    let merged = strip_fences(&merged);
    if merged.trim().is_empty() {
        return Err("the LLM returned an empty document".into());
    }
    check_size(&merged)?;
    Ok((normalized(&merged), true))
}

fn strip_fences(text: &str) -> String {
    let trimmed = text.trim();
    let Some(rest) = trimmed.strip_prefix("```") else { return trimmed.to_string() };
    let rest = rest.split_once('\n').map(|(_, body)| body).unwrap_or("");
    rest.trim_end().strip_suffix("```").unwrap_or(rest).trim().to_string()
}

// --- Tauri commands --------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergedNote {
    pub text: String,
    pub used_llm: bool,
}

#[tauri::command]
pub fn agent_context(state: tauri::State<'_, crate::AppState>) -> Result<AgentContext, String> {
    crate::with_db(&state, |conn| load(conn))
}

#[tauri::command]
pub fn save_agent_context(
    user_md: String,
    soul_md: String,
    project_prompt: String,
    finish_onboarding: Option<bool>,
    state: tauri::State<'_, crate::AppState>,
) -> Result<AgentContext, String> {
    crate::with_db_str(&state, |conn| save(conn, &user_md, &soul_md, &project_prompt))?;
    if finish_onboarding.unwrap_or(false) {
        mark_onboarding_done()?;
    }
    crate::with_db(&state, |conn| load(conn))
}

#[tauri::command]
pub fn skip_agent_onboarding() -> Result<(), String> {
    mark_onboarding_done()
}

#[tauri::command]
pub async fn remember_agent_note(
    target: String,
    note: String,
    current: Option<String>,
    state: tauri::State<'_, crate::AppState>,
) -> Result<MergedNote, String> {
    let target = Target::parse(&target)?;
    // The editor may hold unsaved text; merge into what the user sees.
    let current = match current {
        Some(text) => text,
        None => crate::with_db_str(&state, |conn| current_text(conn, target))?,
    };
    let (text, used_llm) = merge_note(current, target, note).await?;
    Ok(MergedNote { text, used_llm })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_note_adds_notes_section_once() {
        let once = append_note("# User", "Likes short answers");
        assert_eq!(once, "# User\n\n## Notes\n\n- Likes short answers\n");
        let twice = append_note(&once, "Uses Rust");
        assert!(twice.ends_with("- Likes short answers\n\n- Uses Rust\n") || twice.ends_with("- Likes short answers\n- Uses Rust\n"));
        assert_eq!(twice.matches("## Notes").count(), 1);
    }

    #[test]
    fn strips_code_fences() {
        assert_eq!(strip_fences("```markdown\n# A\n- b\n```"), "# A\n- b");
        assert_eq!(strip_fences("# Plain"), "# Plain");
    }

    #[test]
    fn combined_markdown_orders_sections_and_fills_gaps() {
        let text = combined_markdown(&AgentContext { soul_md: "Be kind".into(), user_md: "Rainer".into(), ..Default::default() });
        let soul = text.find("## SOUL.md").unwrap();
        let user = text.find("## USER.md").unwrap();
        let project = text.find("## Project system prompt").unwrap();
        assert!(soul < user && user < project);
        assert!(text.contains("_No project-specific prompt for this workspace._"));
    }

    #[test]
    fn project_prompt_round_trips_in_workspace_settings() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute("CREATE TABLE workspace_setting (key TEXT PRIMARY KEY, value TEXT NOT NULL)", []).unwrap();
        assert_eq!(project_prompt(&conn).unwrap(), "");
        set_project_prompt(&conn, "  Use Rust 2021.  ").unwrap();
        assert_eq!(project_prompt(&conn).unwrap(), "Use Rust 2021.\n");
        set_project_prompt(&conn, "").unwrap();
        assert_eq!(project_prompt(&conn).unwrap(), "");
    }

    #[test]
    fn target_parse_rejects_unknown() {
        assert_eq!(Target::parse("Soul").unwrap(), Target::Soul);
        assert!(Target::parse("../etc").is_err());
    }
}
