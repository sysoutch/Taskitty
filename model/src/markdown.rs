//! Markdown rendering of boards, lists and tasks for export.
//!
//! Pure functions over the in-memory board graph (no I/O), shared by the
//! Tauri IPC command (`export_markdown`), the local API endpoint
//! (`POST /v1/export/markdown`) and therefore the CLI — so a GUI export, an
//! API export and a CLI export of the same scope + filter produce identical
//! output. The renderers honour [`CardFilter`] exactly like the board view:
//! every enabled section must pass; hidden lists/cards are skipped when the
//! `hide_hidden` toggle is on.

use serde::{Deserialize, Serialize};

use crate::filter::{day_prefix, CardFilter};
use crate::{Board, List, Note, Task};

/// Renders a compact board index. Full task details live in the dedicated task
/// exports, so this file intentionally lists only the board's lists.
pub fn render_board(board: &Board, filter: &CardFilter, now_iso: &str) -> String {
    let mut out = format!("# Board: {} (id={})\n\n", board.name, board.id);
    push_export_header(&mut out, now_iso, filter);
    if let Some(description) = &board.description {
        if !description.trim().is_empty() {
            out.push_str(description.trim());
            out.push_str("\n\n");
        }
    }
    for list in &board.lists {
        if filter.hide_hidden && list.hidden {
            continue;
        }
        out.push_str(&format!("- **{}** (id={})\n", inline(&list.name), list.id));
    }
    out.push('\n');
    out
}

/// Renders a compact list index. Full task state and activity is kept in the
/// matching `task-<id>.md` file.
pub fn render_list(board: &Board, list: &List, filter: &CardFilter, now_iso: &str) -> String {
    let mut out = format!("# List: {} (id={})\n\n", list.name, list.id);
    push_export_header(&mut out, now_iso, filter);
    out.push_str(&format!("Board: **{}** (id={})\n\n", board.name, board.id));
    if !filter.hide_hidden || !list.hidden {
        push_task_references(&mut out, list, filter, now_iso);
    } else {
        out.push_str("_This list is hidden and the export filter skips hidden lists._\n");
    }
    out
}

/// Cards of `list` that pass the export filter, plus how many matching cards a
/// positive `filter.limit` omitted. With a limit only the most recently active
/// cards are kept (ordered by last activity, newest first) so exports stay small
/// enough for LLM context; without one the board's original order is preserved.
fn filtered_cards<'a>(list: &'a List, filter: &CardFilter, now_iso: &str) -> (Vec<&'a Task>, usize) {
    let matching: Vec<&Task> = list.tasks.iter().filter(|task| filter.matches(task, now_iso)).collect();
    if filter.limit == 0 || matching.len() <= filter.limit {
        return (matching, 0);
    }
    let mut recent = matching;
    recent.sort_by(|a, b| b.last_activity_key().cmp(a.last_activity_key()).then(b.id.cmp(&a.id)));
    let omitted = recent.len() - filter.limit;
    recent.truncate(filter.limit);
    (recent, omitted)
}

fn push_task_references(out: &mut String, list: &List, filter: &CardFilter, now_iso: &str) {
    let (matching, omitted) = filtered_cards(list, filter, now_iso);
    if matching.is_empty() {
        let total = if list.task_total > 0 { list.task_total } else { list.tasks.len() as i64 };
        out.push_str(&format!("_No cards match the current filter ({} card(s) in this list).\n", total));
        return;
    }
    for task in &matching {
        out.push_str(&format!("- **{}** (id={})\n", inline(&task.name), task.id));
    }
    if omitted > 0 {
        out.push_str(&format!(
            "Showing the {} most recently updated card(s); {} more match but were omitted by the limit.\n",
            matching.len(),
            omitted
        ));
    }
}

/// One `## List:` section: header with match count, then a bullet per card
/// that passes the filter. Lists without matches keep their header so the
/// board structure stays visible in the file.
#[allow(dead_code)] // Kept temporarily for compatibility with older Markdown snapshots.
fn push_list_section(out: &mut String, board: &Board, list: &List, filter: &CardFilter, now_iso: &str) {
    let matching: Vec<&Task> = list.tasks.iter().filter(|t| filter.matches(t, now_iso)).collect();
    out.push_str(&format!(
        "## List: {} (id={}) — board '{}' (id={})\n\n",
        list.name, list.id, board.name, board.id
    ));
    if matching.is_empty() {
        let total = if list.task_total > 0 { list.task_total } else { list.tasks.len() as i64 };
        out.push_str(&format!("_No cards match the current filter ({} card(s) in this list)._\n\n", total));
        return;
    }
    for task in &matching {
        push_card_bullet(out, task);
    }
    out.push('\n');
}

/// `>` header block with export timestamp and the active filter summary
/// (self-describing files: a reader knows exactly what was filtered out).
fn push_export_header(out: &mut String, now_iso: &str, filter: &CardFilter) {
    match filter.describe() {
        Some(description) => out.push_str(&format!("> Exported from Taskitty at `{now_iso}` · filters: {description}\n\n")),
        None => out.push_str(&format!("> Exported from Taskitty at `{now_iso}` (no filters applied)\n\n")),
    }
}

/// One compact bullet per card for board/list scope: checkbox state, name,
/// id, workflow flags, dates, tags, members and checklist progress. Done
/// cards additionally carry their completion note (the latest comment after
/// `done_datetime`) so finished work stays readable in the export.
#[allow(dead_code)] // Used only by the legacy detailed list renderer above.
fn push_card_bullet(out: &mut String, t: &Task) {
    let mut line = format!("- [{}] **{}** (id={})", if t.done { "x" } else { " " }, inline(&t.name), t.id);
    let mut meta: Vec<String> = Vec::new();
    if t.doing {
        meta.push("doing".into());
    }
    if t.on_hold {
        meta.push("on hold".into());
    }
    if t.released {
        meta.push("released".into());
    }
    if t.hidden {
        meta.push("hidden".into());
    }
    if !t.added_datetime.is_empty() {
        meta.push(format!("added {}", day_prefix(&t.added_datetime)));
    }
    if let Some(done) = &t.done_datetime {
        if !done.is_empty() {
            meta.push(format!("done {}", day_prefix(done)));
        }
    }
    if t.has_start_date {
        if let Some(start) = &t.start_datetime {
            meta.push(format!("start {}", day_prefix(start)));
        }
    }
    if t.has_due_date {
        if let Some(due) = &t.due_datetime {
            meta.push(format!("due {}", day_prefix(due)));
        }
    }
    if !t.tags.is_empty() {
        meta.push(format!("tags: {}", t.tags.iter().map(|tag| tag.name.clone()).collect::<Vec<_>>().join(", ")));
    }
    if !t.members.is_empty() {
        meta.push(format!("@{}", t.members.iter().map(|member| member.name.clone()).collect::<Vec<_>>().join(", @")));
    }
    let (done_todos, total_todos): (usize, usize) = t
        .checklists
        .iter()
        .fold((0, 0), |(d, tot), checklist| (d + checklist.todos.iter().filter(|todo| todo.done).count(), tot + checklist.todos.len()));
    if total_todos > 0 {
        meta.push(format!("☑ {done_todos}/{total_todos}"));
    }
    if !meta.is_empty() {
        line.push_str(&format!(" — {}", meta.join(" · ")));
    }
    out.push_str(&line);
    if t.done {
        if let Some(note) = t.completion_note() {
            let text: String = note.message.chars().take(500).collect();
            let truncated = note.message.chars().count() > 500;
            let flat = text.replace('\n', " ");
            out.push_str(&format!("\n  > Completion note: {}{}", flat, if truncated { "…" } else { "" }));
        }
    }
    out.push('\n');
}

/// Collapses whitespace runs of a value into single spaces so it stays on one
/// Markdown line (names/titles must not break the bullet layout).
fn inline(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Renders one workspace note as a standalone Markdown document (the Notes
/// view's "Export Markdown" button). The heading follows the other export
/// renderers — `# Note: <title> (id=<id>)` — so a reader can identify the note
/// and the Notes view's import parser can recover the plain title when
/// the file is imported again. The body is the note's own Markdown source,
/// trimmed, so the file round-trips through the Notes editor unchanged.
pub fn render_note(note: &Note) -> String {
    let mut out = format!("# Note: {} (id={})\n\n", inline(&note.title), note.id);
    match &note.content {
        Some(content) if !content.trim().is_empty() => {
            out.push_str(content.trim());
            out.push('\n');
        }
        _ => out.push_str("_This note has no content yet._\n"),
    }
    out
}

/// Renders one task in full detail: state, dates, tags, members, milestones,
/// description, checklists and every comment (with author + timestamp). Used
/// by the per-card "Export task as markdown" action; filters do not apply to
/// an explicitly requested single card.
pub fn render_task(task: &Task, list_name: Option<&str>, now_iso: &str) -> String {
    let mut out = format!("# Task: {} (id={})\n\n", task.name, task.id);
    out.push_str(&format!("> Exported from Taskitty at `{now_iso}`.\n\n"));

    let mut state: Vec<&str> = Vec::new();
    if task.done {
        state.push("done");
    }
    if task.doing {
        state.push("doing");
    }
    if task.on_hold {
        state.push("on hold");
    }
    if task.released {
        state.push("released");
    }
    if task.hidden {
        state.push("hidden");
    }
    out.push_str(&format!(
        "- **State:** {}\n",
        if state.is_empty() { "open".to_string() } else { state.join(", ") }
    ));
    match list_name {
        Some(name) => out.push_str(&format!("- **List:** {} (id={})\n", name, task.list_id)),
        None => out.push_str(&format!("- **List:** id={}\n", task.list_id)),
    }
    if !task.added_datetime.is_empty() {
        out.push_str(&format!("- **Added:** {}\n", task.added_datetime));
    }
    if task.has_start_date {
        if let Some(start) = &task.start_datetime {
            out.push_str(&format!("- **Start:** {}\n", start));
        }
    }
    if task.has_due_date {
        if let Some(due) = &task.due_datetime {
            out.push_str(&format!("- **Due:** {}\n", due));
        }
    }
    if !task.tags.is_empty() {
        out.push_str(&format!(
            "- **Tags:** {}\n",
            task.tags.iter().map(|tag| tag.name.clone()).collect::<Vec<_>>().join(", ")
        ));
    }
    if !task.members.is_empty() {
        out.push_str(&format!(
            "- **Members:** {}\n",
            task.members.iter().map(|member| format!("@{}", member.name)).collect::<Vec<_>>().join(" ")
        ));
    }
    if !task.milestones.is_empty() {
        out.push_str(&format!(
            "- **Milestones:** {}\n",
            task.milestones.iter().map(|ms| ms.name.clone()).collect::<Vec<_>>().join(", ")
        ));
    }

    out.push_str("\n## Description\n\n");
    match &task.description {
        Some(description) if !description.trim().is_empty() => {
            out.push_str(description.trim());
            out.push_str("\n");
        }
        _ => out.push_str("_No description._\n"),
    }

    if !task.checklists.is_empty() {
        out.push_str("\n## Checklists\n\n");
        for checklist in &task.checklists {
            out.push_str(&format!("### {} (id={})\n\n", inline(&checklist.name), checklist.id));
            for todo in &checklist.todos {
                out.push_str(&format!("- [{}] {}\n", if todo.done { "x" } else { " " }, inline(&todo.name)));
            }
            out.push('\n');
        }
    }

    out.push_str(&format!("\n## Comments ({})\n\n", task.comments.len()));
    if task.comments.is_empty() {
        out.push_str("_No comments._\n");
    } else {
        for comment in &task.comments {
            let author = comment.author_name.clone().unwrap_or_else(|| "unknown".into());
            out.push_str(&format!("> **{}** — {}\n", inline(&author), comment.added_datetime));
            for line in comment.message.lines() {
                out.push_str(&format!("> {}\n", line));
            }
            out.push('\n');
        }
    }
    out
}
/// The scope of one export request. Shared by the Tauri command, the local
/// API and the CLI so every surface accepts the same values (`"board"`,
/// `"list"`, `"task"`, `"workspace"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportScope {
    /// Every list of the board with its matching cards.
    Board,
    /// One list (its cards are filtered like in [`render_board`]).
    List,
    /// One card with full detail; filters do not apply to an explicitly
    /// requested single card.
    Task,
    /// Every board of the workspace database (task 6); `board_id`, `list_id`
    /// and `task_id` are ignored. Rendered by [`render_workspace`].
    Workspace,
    /// Changelog / progress report: shows task state changes over a date range
    /// (created, moved between lists, marked done/released). Accepts the same
    /// filters as board export plus `from_date`/`to_date` and `state_filter`.
    Changelog,
}

impl std::fmt::Display for ExportScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            ExportScope::Board => "board",
            ExportScope::List => "list",
            ExportScope::Task => "task",
            ExportScope::Workspace => "workspace",
            ExportScope::Changelog => "changelog",
        };
        f.write_str(name)
    }
}

impl std::str::FromStr for ExportScope {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "board" => Ok(ExportScope::Board),
            "list" => Ok(ExportScope::List),
            "task" => Ok(ExportScope::Task),
            "workspace" => Ok(ExportScope::Workspace),
            "changelog" => Ok(ExportScope::Changelog),
            other => Err(format!("unknown export scope '{other}' (expected board, list, task, workspace or changelog)")),
        }
    }
}

/// Renders the requested `scope` from a fully loaded board graph.
///
/// - [`ExportScope::Board`] → [`render_board`] with `filter`.
/// - [`ExportScope::List`] → requires `list_id`; that list's cards are filtered.
/// - [`ExportScope::Task`] → requires `task_id`; full card detail, no filter.
/// - [`ExportScope::Workspace`] → rejected here; it spans every board of the
///   database and is rendered by [`render_workspace`].
/// - [`ExportScope::Changelog`] → renders a changelog/progress report via
///   [`render_changelog`], showing task state changes over time.
pub fn render_scope(
    board: &Board,
    scope: ExportScope,
    list_id: Option<i64>,
    task_id: Option<i64>,
    filter: &CardFilter,
    now_iso: &str,
) -> Result<String, String> {
    match scope {
        ExportScope::Board => Ok(render_board(board, filter, now_iso)),
        ExportScope::List => {
            let id = list_id.ok_or_else(|| "scope 'list' requires a list_id".to_string())?;
            let list = board
                .lists
                .iter()
                .find(|l| l.id == id)
                .ok_or_else(|| format!("list {id} not found on board '{}' (id={})", board.name, board.id))?;
            Ok(render_list(board, list, filter, now_iso))
        }
        ExportScope::Task => {
            let id = task_id.ok_or_else(|| "scope 'task' requires a task_id".to_string())?;
            for list in &board.lists {
                if let Some(task) = list.tasks.iter().find(|t| t.id == id) {
                    return Ok(render_task(task, Some(&list.name), now_iso));
                }
            }
            Err(format!("task {id} not found on board '{}' (id={})", board.name, board.id))
        }
        ExportScope::Workspace => Err("scope 'workspace' spans every board of the database; use render_workspace".to_string()),
        ExportScope::Changelog => Ok(render_changelog(board, filter, now_iso)),
    }
}

/// How a board export is packaged. Shared by every surface so the GUI, API and
/// CLI accept the same values (`"single"` or `"lists"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    /// One combined Markdown file for the whole board (the historical default).
    Single,
    /// One Markdown file per list; hidden lists are skipped when the filter hides them.
    Lists,
}

impl std::fmt::Display for ExportFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            ExportFormat::Single => "single",
            ExportFormat::Lists => "lists",
        };
        f.write_str(name)
    }
}

impl std::str::FromStr for ExportFormat {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "single" => Ok(ExportFormat::Single),
            "lists" => Ok(ExportFormat::Lists),
            other => Err(format!("unknown export format '{other}' (expected single or lists)")),
        }
    }
}

/// One `(filename, markdown)` pair for a per-list board export. Filenames are
/// stable and unique (`list-<id>.md`) so callers can write them to disk without
/// collisions; the list name is already in each file's header.
pub fn render_board_lists(board: &Board, filter: &CardFilter, now_iso: &str) -> Vec<(String, String)> {
    let mut files = vec![(format!("board-{}.md", board.id), render_board(board, filter, now_iso))];
    for list in board.lists.iter().filter(|list| !(filter.hide_hidden && list.hidden)) {
        files.push((format!("list-{}.md", list.id), render_list(board, list, filter, now_iso)));
        let (cards, _omitted) = filtered_cards(list, filter, now_iso);
        for task in cards {
            files.push((format!("task-{}.md", task.id), render_task(task, Some(&list.name), now_iso)));
        }
    }
    files
}

/// One `(filename, markdown)` pair per file for a whole-workspace export (task 6).
/// Every board of the workspace is exported in database order; with
/// [`ExportFormat::Single`] each contributes its compact index file and with
/// [`ExportFormat::Lists`] the full per-list/per-card set from
/// [`render_board_lists`]. Filenames stay unique across boards because they are
/// keyed by globally unique board/list/task ids.
pub fn render_workspace(boards: &[Board], format: ExportFormat, filter: &CardFilter, now_iso: &str) -> Vec<(String, String)> {
    let mut files = Vec::new();
    for board in boards {
        match format {
            ExportFormat::Single => files.push((format!("board-{}.md", board.id), render_board(board, filter, now_iso))),
            ExportFormat::Lists => files.extend(render_board_lists(board, filter, now_iso)),
        }
    }
    files
}
/// Renders a changelog / progress report for the given board. Shows task state
/// changes (created, moved between lists, marked done/released) within the
/// optional date range and respecting all other filters (tags, members, etc.).
/// Output is grouped by event type with timestamps, suitable for LLM context or
/// human-readable progress reports.
pub fn render_changelog(board: &Board, filter: &CardFilter, now_iso: &str) -> String {
    let mut out = format!("# Changelog / Progress Report — {} (id={})\n\n", board.name, board.id);
    push_export_header(&mut out, now_iso, filter);

    struct Event<'a> {
        kind: &'static str,
        task: &'a Task,
        list_name: &'a str,
        datetime: Option<&'a str>,
        details: String,
    }

    let mut events: Vec<Event> = Vec::new();

    for list in &board.lists {
        if filter.hide_hidden && list.hidden {
            continue;
        }
        for task in &list.tasks {
            if filter.hide_hidden && task.hidden {
                continue;
            }
            let list_name = &list.name;

            // Created event
            if !task.added_datetime.is_empty() && filter.matches_changelog_created(task) {
                events.push(Event { kind: "created", task, list_name, datetime: Some(&task.added_datetime), details: String::new() });
            }

            // Done event
            if let Some(ref done_dt) = task.done_datetime {
                if !done_dt.is_empty() && filter.matches_changelog_done(task) {
                    events.push(Event { kind: "done", task, list_name, datetime: Some(done_dt), details: format!(" (version {})", task.done_in_version.as_deref().unwrap_or("")) });
                }
            }

            // Released event
            if let Some(ref rel_dt) = task.released_datetime {
                if !rel_dt.is_empty() && filter.matches_changelog_released(task) {
                    events.push(Event { kind: "released", task, list_name, datetime: Some(rel_dt), details: format!(" (version {})", task.released_in_version.as_deref().unwrap_or("")) });
                }
            }

            // Moved/edited event
            if !task.edited_datetime.is_empty() && filter.matches_changelog_moved(task) {
                events.push(Event { kind: "moved", task, list_name, datetime: Some(&task.edited_datetime), details: format!(" to **{}**", list_name) });
            }
        }
    }

    // Sort by datetime descending (most recent first)
    events.sort_by(|a, b| {
        let da = a.datetime.unwrap_or("");
        let db = b.datetime.unwrap_or("");
        db.cmp(da).then(b.task.id.cmp(&a.task.id))
    });

    if events.is_empty() {
        out.push_str("_No changelog events found for the selected filters._\n");
        return out;
    }

    let mut current_kind: Option<&str> = None;
    for ev in &events {
        if Some(ev.kind) != current_kind {
            current_kind = Some(ev.kind);
            let header = match ev.kind {
                "created" => "## Created",
                "done" => "## Done",
                "released" => "## Released",
                "moved" => "## Moved / Edited",
                _ => "## Other",
            };
            out.push_str(&format!("\n{}\n\n", header));
        }

        let dt = ev.datetime.unwrap_or("unknown");
        let day = &dt[..10];
        let time = if dt.len() > 19 { &dt[11..19] } else { "" };

        out.push_str(&format!("- **{}** (id={}) — {} at {}{}\n", inline(&ev.task.name), ev.task.id, ev.kind, day, time));
        if !ev.details.is_empty() {
            out.push_str(&format!("  {}\n", ev.details));
        }

        let mut meta_parts: Vec<String> = Vec::new();
        if !ev.task.tags.is_empty() {
            let tag_names: Vec<&str> = ev.task.tags.iter().map(|t| t.name.as_str()).collect();
            meta_parts.push(format!("tags: {}", tag_names.join(", ")));
        }
        if !ev.task.members.is_empty() {
            let member_names: Vec<&str> = ev.task.members.iter().map(|m| m.name.as_str()).collect();
            meta_parts.push(format!("members: @{}", member_names.join(" @")));
        }
        if !meta_parts.is_empty() {
            out.push_str(&format!("  {}\n", meta_parts.join(", ")));
        }

        if ev.kind == "done" {
            if let Some(note) = ev.task.completion_note() {
                out.push_str(&format!("  > **{}** — {}:\n{}\n", note.author_name.as_deref().unwrap_or("anonymous"), &note.added_datetime[..10], note.message.lines().map(|l| format!("  > {}", l)).collect::<Vec<_>>().join("\n")));
            }
        }
        out.push('\n');
    }

    let created = events.iter().filter(|e| e.kind == "created").count();
    let done = events.iter().filter(|e| e.kind == "done").count();
    let released = events.iter().filter(|e| e.kind == "released").count();
    let moved = events.iter().filter(|e| e.kind == "moved").count();

    out.push_str(&format!("\n---\n\n**Summary:** {} created, {} done, {} released, {} moved/edited ({} total events)\n", created, done, released, moved, events.len()));
    if let Some(desc) = filter.describe() {
        out.push_str(&format!("**Filters:** {}\n", desc));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Checklist, Comment, Member, Tag, Todo};

    const NOW: &str = "2026-09-07T18:35:00.000Z";

    fn task(id: i64, name: &str) -> Task {
        let mut t = Task::default();
        t.id = id;
        t.name = name.into();
        t.added_datetime = "2026-09-01T08:00:00.000Z".into();
        t
    }

    fn board_with_cards() -> Board {
        let mut board = Board::default();
        board.id = 3;
        board.name = "General".into();
        board.description = Some("Project board".into());

        let mut list = List::default();
        list.id = 6;
        list.board_id = 3;
        list.name = "Doing".into();
        list.task_total = 2;

        let mut open = task(92, "Stretch calendar");
        open.doing = true;
        open.has_due_date = true;
        open.due_datetime = Some("2026-09-08T18:34:00.000Z".into());
        let mut tag = Tag::default();
        tag.id = 144;
        tag.name = "Feature".into();
        open.tags.push(tag);
        list.tasks.push(open);

        let mut done_card = task(91, "Fix calendar stretch");
        done_card.done = true;
        done_card.done_datetime = Some("2026-09-07T10:00:00.000Z".into());
        let note = Comment {
            id: 5,
            card_id: 91,
            message: "Root cause was the viewport clamp.\nFixed with min-height: 0.".into(),
            added_datetime: "2026-09-07T10:05:00.000Z".into(),
            author_name: Some("Rainer".into()),
            ..Default::default()
        };
        done_card.comments.push(note);
        list.tasks.push(done_card);
        board.lists.push(list);

        let mut hidden_list = List::default();
        hidden_list.id = 11;
        hidden_list.board_id = 3;
        hidden_list.name = "On Hold".into();
        hidden_list.hidden = true;
        hidden_list.tasks.push(task(80, "Parked idea"));
        board.lists.push(hidden_list);

        board
    }

    #[test]
    fn board_export_is_a_compact_list_index() {
        let md = render_board(&board_with_cards(), &CardFilter::default(), NOW);
        assert!(md.starts_with("# Board: General (id=3)\n\n"));
        assert!(md.contains("> Exported from Taskitty at `2026-09-07T18:35:00.000Z` (no filters applied)"));
        assert!(md.contains("- **Doing** (id=6)"));
        assert!(md.contains("- **On Hold** (id=11)"));
        assert!(!md.contains("Stretch calendar"));
        assert!(!md.contains("Fix calendar stretch"));
    }

    #[test]
    fn board_export_hides_hidden_lists_and_applies_filters() {
        let filter = CardFilter { hide_hidden: true, ..Default::default() };
        let md = render_board(&board_with_cards(), &filter, NOW);
        assert!(!md.contains("On Hold"), "hidden list must be skipped");
        assert!(md.contains("filters: hide-hidden"));

        // Task filters do not add task details to the compact board index.
        let by_tag = CardFilter { tags: vec![144], ..Default::default() };
        let md = render_board(&board_with_cards(), &by_tag, NOW);
        assert!(md.contains("Doing"));
        assert!(md.contains("On Hold"));
        assert!(!md.contains("Stretch calendar"));
    }

    #[test]
    fn task_export_carries_full_detail() {
        let mut t = task(92, "Stretch calendar");
        t.doing = true;
        t.has_due_date = true;
        t.due_datetime = Some("2026-09-08T18:34:00.000Z".into());
        let mut tag = Tag::default();
        tag.id = 144;
        tag.name = "Feature".into();
        t.tags.push(tag);
        let mut member = Member::default();
        member.id = 1;
        member.name = "Rainer".into();
        t.members.push(member);
        t.description = Some("Make the grid stretch.\n\nWith details.".into());

        let mut checklist = Checklist::default();
        checklist.id = 7;
        checklist.name = "Steps".into();
        let mut todo = Todo::default();
        todo.id = 1;
        todo.name = "Measure cell".into();
        todo.done = true;
        checklist.todos.push(todo);
        t.checklists.push(checklist);

        let comment = Comment {
            id: 5,
            card_id: 92,
            message: "line one\nline two".into(),
            added_datetime: "2026-09-07T18:40:00.000Z".into(),
            author_name: Some("Rainer".into()),
            ..Default::default()
        };
        t.comments.push(comment);

        let md = render_task(&t, Some("Doing"), NOW);
        assert!(md.starts_with("# Task: Stretch calendar (id=92)\n\n"));
        assert!(md.contains("- **State:** doing"));
        assert!(md.contains("- **List:** Doing (id="));
        assert!(md.contains("- **Due:** 2026-09-08T18:34:00.000Z"));
        assert!(md.contains("- **Tags:** Feature"));
        assert!(md.contains("- **Members:** @Rainer"));
        assert!(md.contains("## Description\n\nMake the grid stretch.\n\nWith details."));
        assert!(md.contains("### Steps (id=7)"));
        assert!(md.contains("- [x] Measure cell"));
        assert!(md.contains("## Comments (1)"));
        assert!(md.contains("> **Rainer** — 2026-09-07T18:40:00.000Z"));
        assert!(md.contains("> line one\n> line two"));
    }

    #[test]
    fn task_export_handles_empty_card() {
        let t = task(1, "Bare");
        let md = render_task(&t, None, NOW);
        assert!(md.contains("- **State:** open"));
        assert!(md.contains("_No description._"));
        assert!(!md.contains("## Checklists"), "no checklist section when empty");
        assert!(md.contains("## Comments (0)"));
        assert!(md.contains("_No comments._"));
    }

    #[test]
    fn list_export_covers_one_list_with_board_context() {
        let board = board_with_cards();
        let list = &board.lists[0];
        let md = render_list(&board, list, &CardFilter::default(), NOW);
        assert!(md.starts_with("# List: Doing (id=6)\n\n"));
        assert!(md.contains("Board: **General** (id=3)"));
        assert!(md.contains("- **Stretch calendar** (id=92)"));
        assert!(!md.contains("Parked idea"), "other lists must not leak in");
    }

    #[test]
    fn render_scope_dispatches_and_reports_missing_targets() {
        let board = board_with_cards();

        // Board scope equals render_board.
        let via_scope = render_scope(&board, ExportScope::Board, None, None, &CardFilter::default(), NOW).unwrap();
        assert_eq!(via_scope, render_board(&board, &CardFilter::default(), NOW));

        // List scope finds the list by id and includes its board context.
        let via_list = render_scope(&board, ExportScope::List, Some(6), None, &CardFilter::default(), NOW).unwrap();
        assert!(via_list.starts_with("# List: Doing (id=6)\n\n"));

        // Task scope finds the card in whichever list holds it.
        let via_task = render_scope(&board, ExportScope::Task, None, Some(92), &CardFilter::default(), NOW).unwrap();
        assert!(via_task.starts_with("# Task: Stretch calendar (id=92)\n\n"));
        assert!(via_task.contains("- **List:** Doing (id="));

        // Missing ids produce actionable errors.
        let err = render_scope(&board, ExportScope::List, None, None, &CardFilter::default(), NOW).unwrap_err();
        assert!(err.contains("requires a list_id"), "{err}");
        let err = render_scope(&board, ExportScope::List, Some(999), None, &CardFilter::default(), NOW).unwrap_err();
        assert!(err.contains("list 999 not found"), "{err}");
        let err = render_scope(&board, ExportScope::Task, None, Some(424242), &CardFilter::default(), NOW).unwrap_err();
        assert!(err.contains("task 424242 not found"), "{err}");

        // Scope strings round-trip for API/CLI clients.
        assert_eq!("list".parse::<ExportScope>().unwrap(), ExportScope::List);
        assert!("bogus".parse::<ExportScope>().is_err());
    }

    #[test]
    fn board_lists_export_emits_the_full_board_list_task_hierarchy() {
        let board = board_with_cards();
        // Default filter: both lists (Doing + hidden On Hold) are included.
        let files = render_board_lists(&board, &CardFilter::default(), NOW);
        assert_eq!(files.len(), 6, "board, two lists, and three tasks");
        assert_eq!(files[0].0, "board-3.md");
        assert_eq!(files[1].0, "list-6.md");
        assert_eq!(files[2].0, "task-92.md");
        assert!(files[2].1.starts_with("# Task: Stretch calendar (id=92)\n\n"));
        assert_eq!(files[5].0, "task-80.md");
        assert!(files[5].1.contains("Parked idea"));

        // hide_hidden drops the hidden list.
        let filter = CardFilter { hide_hidden: true, ..Default::default() };
        let files = render_board_lists(&board, &filter, NOW);
        assert_eq!(files.len(), 4, "hidden list and its task are skipped");
        assert_eq!(files[0].0, "board-3.md");
        assert_eq!(files[1].0, "list-6.md");

        // Format strings round-trip for API/CLI clients.
        assert_eq!("lists".parse::<ExportFormat>().unwrap(), ExportFormat::Lists);
        assert_eq!("single".parse::<ExportFormat>().unwrap(), ExportFormat::Single);
        assert!(matches!(ExportFormat::Lists.to_string().as_str(), "lists"));
        assert!("bogus".parse::<ExportFormat>().is_err());
    }

    #[test]
    fn limit_keeps_only_the_most_recently_updated_cards() {
        let mut board = Board::default();
        board.id = 3;
        board.name = "General".into();
        let mut list = List::default();
        list.id = 6;
        list.board_id = 3;
        list.name = "Doing".into();
        list.task_total = 3;

        // Board order is oldest -> newest activity on purpose.
        let mut old = task(1, "Old card");
        old.last_activity_datetime = "2026-08-01T09:00:00.000Z".into();
        list.tasks.push(old);
        let mut mid = task(2, "Middle card");
        mid.last_activity_datetime = "2026-09-01T09:00:00.000Z".into();
        list.tasks.push(mid);
        let mut new = task(3, "New card");
        new.last_activity_datetime = "2026-09-06T09:00:00.000Z".into();
        list.tasks.push(new);
        board.lists.push(list);

        // No limit: every card is exported in board order.
        let files = render_board_lists(&board, &CardFilter::default(), NOW);
        assert_eq!(files.len(), 5, "board + list + three tasks");
        assert_eq!(files[2].0, "task-1.md");

        // Limit of two: only the two most recently active cards remain.
        let filter = CardFilter { limit: 2, ..Default::default() };
        let files = render_board_lists(&board, &filter, NOW);
        assert_eq!(files.len(), 4, "board + list + two capped tasks");
        assert_eq!(files[2].0, "task-3.md", "newest card first");
        assert_eq!(files[3].0, "task-2.md");

        // The list index names the kept cards and notes the omission.
        let list_md = &files[1].1;
        assert!(list_md.contains("- **New card** (id=3)"));
        assert!(list_md.contains("- **Middle card** (id=2)"));
        assert!(!list_md.contains("Old card"));
        assert!(list_md.contains(
            "Showing the 2 most recently updated card(s); 1 more match but were omitted by the limit."
        ));

        // The export header self-describes the active cap.
        assert!(list_md.contains("filters: limit 2"));
    }

    #[test]
    fn max_age_days_limits_exports_to_recently_active_cards() {
        let mut board = Board::default();
        board.id = 3;
        board.name = "General".into();
        let mut list = List::default();
        list.id = 6;
        list.board_id = 3;
        list.name = "Doing".into();
        list.task_total = 2;

        let mut fresh = task(1, "Fresh card");
        fresh.last_activity_datetime = "2026-09-06T09:00:00.000Z".into(); // one day before NOW
        list.tasks.push(fresh);
        let mut stale = task(2, "Stale card");
        stale.last_activity_datetime = "2026-08-01T09:00:00.000Z".into(); // 37 days before NOW
        list.tasks.push(stale);
        board.lists.push(list);

        let filter = CardFilter { max_age_days: 7, ..Default::default() };
        let files = render_board_lists(&board, &filter, NOW);
        assert_eq!(files.len(), 3, "board + list + only the fresh task");
        assert_eq!(files[2].0, "task-1.md");

        // Combined with a limit: freshness first, then the cap.
        let filter = CardFilter { max_age_days: 7, limit: 1, ..Default::default() };
        let md = render_list(&board, &board.lists[0], &filter, NOW);
        assert!(md.contains("- **Fresh card** (id=1)"));
        assert!(!md.contains("Stale card"));
    }

    #[test]
    fn note_export_keeps_the_title_on_one_heading_line() {
        let note = Note {
            id: 7,
            title: "Release   plan\nfor Q4".into(),
            content: Some("  Ship it.\n\n- [x] tests\n  ".into()),
        };
        let md = render_note(&note);
        assert!(md.starts_with("# Note: Release plan for Q4 (id=7)\n\n"));
        assert!(md.contains("Ship it.\n\n- [x] tests\n"));
        assert!(md.ends_with('\n'));
    }

    #[test]
    fn note_export_marks_an_empty_note() {
        let note = Note { id: 9, title: "Scratch".into(), content: Some("   ".into()) };
        assert_eq!(render_note(&note), "# Note: Scratch (id=9)\n\n_This note has no content yet._\n");
    }
}

