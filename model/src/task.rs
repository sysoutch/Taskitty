use serde::{Deserialize, Serialize};

use crate::checklist::Checklist;
use crate::comment::Comment;
use crate::member::Member;
use crate::milestone::Milestone;
use crate::tag::Tag;

/// A task / card (`card` table). Mirrors `UR_TkTask`.
///
/// Datetime fields are ISO-8601 UTC strings or `None` (SQL NULL). The nested
/// `tags`, `checklists`, `comments` and `milestones` vectors are transient:
/// they come from join tables (`card_tag`, ...), not the `card` row itself, and
/// are ignored when a task is saved.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub id: i64,

    /// C# `trelloCardId`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trello_card_id: Option<String>,
    /// C# `trelloCardUrl`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trello_card_url: Option<String>,

    /// C# `authorId` (member id, NULL allowed).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author_id: Option<i64>,
    /// C# `listId`.
    pub list_id: i64,
    /// Display order within the list (dense, 0-based).
    pub position: i64,

    // --- Core fields --------------------------------------------------------
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// C# `description` (NULL in the database means empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,

    /// C# `hasTaskColor` + `taskColor`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub has_color: bool,

    // --- State flags --------------------------------------------------------
    pub hidden: bool,
    pub done: bool,
    /// C# `released` (a task that shipped).
    pub released: bool,
    pub doing: bool,
    pub on_hold: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_datetime: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_in_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released_datetime: Option<String>,
    /// C# `releasedInVersion`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released_in_version: Option<String>,

    // --- Activity tracking --------------------------------------------------
    /// ISO-8601 UTC; set on creation.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub added_datetime: String,
    /// C# `addedInVersion`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added_in_version: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub edited_datetime: String,
    /// C# `editedInVersion`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edited_in_version: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub last_activity_datetime: String,

    // --- Recurring tasks ----------------------------------------------------
    /// C# `repeat`.
    pub repeat: bool,
    /// ISO-8601 UTC or None.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat_end_date_time: Option<String>,
    /// Interval (C# `repeatInterval`, dense integer).
    pub repeat_interval: i64,
    /// C# `repeatUnit` (stored as TEXT in the database).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat_unit: Option<String>,
    /// C# `repeatDayOfWeek` / `RepeatOrdinalInMonth` / `RepeatMonthOfYear`
    /// (0 means not set).
    pub repeat_day_of_week: i64,
    pub repeat_ordinal_in_month: i64,
    pub repeat_month_of_year: i64,

    // --- Dates ----------------------------------------------------------------
    /// C# `hasStartDate` + `startDate`.
    pub has_start_date: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_datetime: Option<String>,
    /// C# `hasDueDate` + `dueDateTime`.
    pub has_due_date: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_datetime: Option<String>,

    // --- Cover -----------------------------------------------------------------
    /// C# `coverAttachmentId` (attachment id or NULL).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_attachment_id: Option<i64>,

    // --- Estimated completion duration ---------------------------------------
    /// C# `useEstimatedCompletionDuration`.
    pub use_estimated_completion_duration: bool,
    /// Units are stored as TEXT in the database.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_estimated_completion_time_unit: Option<String>,
    /// Minutes (C# `float`).
    pub min_estimated_completion_time: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_estimated_completion_time_unit: Option<String>,
    pub max_estimated_completion_time: f64,

    // --- Soft delete -----------------------------------------------------------
    /// C# `deleted`. Rust app v0.1 hard-deletes instead; kept for file compat.
    pub deleted: bool,

    // --- Transient (join tables) -----------------------------------------------
    pub tags: Vec<Tag>,
    pub checklists: Vec<Checklist>,
    pub comments: Vec<Comment>,
    /// Milestones linked via `card_milestone`; their own `tasks` stay empty.
    pub milestones: Vec<Milestone>,
    /// Members assigned to the card (`card_member`).
    pub members: Vec<Member>,
}

impl Task {
    /// Most recent timestamp on this card, for "latest / last updated" ordering
    /// and freshness filters in exports: `last_activity_datetime` is stamped on
    /// every state change, list move and field edit; fall back to the last field
    /// edit and then creation time when it is empty. ISO-8601 UTC strings sort
    /// chronologically, so plain string comparison orders cards by recency.
    pub fn last_activity_key(&self) -> &str {
        if !self.last_activity_datetime.is_empty() {
            return self.last_activity_datetime.as_str();
        }
        if !self.edited_datetime.is_empty() {
            return self.edited_datetime.as_str();
        }
        self.added_datetime.as_str()
    }

    /// The card's completion note. Mirrors the Progress Report done-message
    /// convention (see `get_report_tasks` in src-tauri/src/query.rs), so every
    /// UI surface highlights exactly the comment reports use.
    ///
    /// Two creation orders exist in real data:
    /// - UI flow: the card is marked done first, then the note is written —
    ///   the latest comment **at/after** `done_datetime` wins.
    /// - API/CLI flow (`reflections` before `done`): the note predates
    ///   `done_datetime`. When no post-done comment exists, fall back to the
    ///   latest comment overall — the last word on the card before it closed.
    ///
    /// `None` when the card was never marked done or has no comments at all.
    pub fn completion_note(&self) -> Option<&Comment> {
        let done_at = self.done_datetime.as_deref().filter(|value| !value.is_empty())?;
        self.comments
            .iter()
            .filter(|comment| comment.added_datetime.as_str() >= done_at)
            .max_by(|a, b| a.added_datetime.cmp(&b.added_datetime).then(a.id.cmp(&b.id)))
            .or_else(|| {
                self.comments
                    .iter()
                    .max_by(|a, b| a.added_datetime.cmp(&b.added_datetime).then(a.id.cmp(&b.id)))
            })
    }

    /// Returns the card's current state string for changelog/state filtering.
    pub fn current_state(&self) -> &'static str {
        if self.done { "done" } else if self.released { "released" } else if self.on_hold { "on_hold" } else if self.doing { "doing" } else { "open" }
    }

}

/// Splits a finishing-comment Todos section into task titles (card 129): one per
/// non-empty line, with a single leading list marker (`-`, `*`, `•`, or a numbered
/// prefix like `1.` / `2)`) stripped. Empty lines and marker-only lines yield nothing.
pub fn parse_todo_lines(text: &str) -> Vec<String> {
    text.lines().filter_map(|raw| {
        let mut line = raw.trim();
        if line.is_empty() { return None; }
        let first = line.chars().next()?;
        match first {
            '-' | '*' | '•' => line = &line[first.len_utf8()..].trim_start(),
            c if c.is_ascii_digit() => {
                // Numbered marker: a digit run directly followed by '.' or ')'.
                let rest = &line[c.len_utf8()..];
                if let Some((idx, sep)) = rest.char_indices().find(|&(_, ch)| matches!(ch, '.' | ')')) {
                    if rest[..idx].chars().all(|ch| ch.is_ascii_digit()) {
                        line = &rest[idx + sep.len_utf8()..].trim_start();
                    }
                }
            }
            _ => {}
        }
        let line = line.trim();
        (!line.is_empty()).then(|| line.to_string())
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comment(id: i64, added: &str) -> Comment {
        Comment { id, message: format!("c{id}"), added_datetime: added.to_string(), ..Default::default() }
    }

    #[test]
    fn completion_note_is_latest_comment_at_or_after_done() {
        let mut task = Task::default();
        task.done_datetime = Some("2026-01-10T09:00:00.000Z".into());
        task.comments = vec![
            comment(1, "2026-01-09T08:00:00.000Z"), // before done — ignored
            comment(2, "2026-01-10T09:30:00.000Z"), // after done
            comment(3, "2026-01-11T10:00:00.000Z"), // latest — wins
        ];
        assert_eq!(task.completion_note().map(|c| c.id), Some(3));
    }

    #[test]
    fn completion_note_requires_done_datetime() {
        let mut task = Task::default();
        task.comments = vec![comment(1, "2026-01-10T09:30:00.000Z")];
        assert_eq!(task.completion_note(), None);
    }

    #[test]
    fn completion_note_ties_break_to_newest_comment() {
        let mut task = Task::default();
        task.done_datetime = Some("2026-01-10T09:00:00.000Z".into());
        task.comments = vec![comment(5, "2026-01-10T09:30:00.000Z"), comment(7, "2026-01-10T09:30:00.000Z")];
        assert_eq!(task.completion_note().map(|c| c.id), Some(7));
    }

    #[test]
    fn completion_note_falls_back_to_latest_pre_done_comment() {
        // API/CLI flow: reflections written just before `done` — the note
        // predates done_datetime, so no post-done comment exists.
        let mut task = Task::default();
        task.done_datetime = Some("2026-01-10T09:00:00.000Z".into());
        task.comments = vec![
            comment(1, "2026-01-08T08:00:00.000Z"), // early progress note
            comment(2, "2026-01-10T08:59:59.000Z"), // reflection — latest overall, wins
        ];
        assert_eq!(task.completion_note().map(|c| c.id), Some(2));
    }

    #[test]
    fn completion_note_prefers_post_done_over_pre_done() {
        let mut task = Task::default();
        task.done_datetime = Some("2026-01-10T09:00:00.000Z".into());
        task.comments = vec![
            comment(1, "2026-01-10T08:59:00.000Z"), // pre-done reflection
            comment(2, "2026-01-10T09:00:30.000Z"), // post-done note — wins
        ];
        assert_eq!(task.completion_note().map(|c| c.id), Some(2));
    }

    #[test]
    fn completion_note_fallback_needs_done_datetime() {
        // Never marked done: no fallback, even though comments exist.
        let mut task = Task::default();
        task.comments = vec![comment(1, "2026-01-10T09:30:00.000Z")];
        assert_eq!(task.completion_note(), None);
    }

    #[test]
    fn completion_note_empty_when_no_comments() {
        let mut task = Task::default();
        task.done_datetime = Some("2026-01-10T09:00:00.000Z".into());
        assert_eq!(task.completion_note(), None);
    }

    #[test]
    fn todo_lines_plain() {
        assert_eq!(parse_todo_lines("fix the flaky test\nadd docs"), vec!["fix the flaky test", "add docs"]);
    }

    #[test]
    fn todo_lines_strips_bullets_and_numbered_markers() {
        let text = "- first item\n* second item\n• third item\n1. numbered one\n2) numbered two";
        assert_eq!(parse_todo_lines(text), vec!["first item", "second item", "third item", "numbered one", "numbered two"]);
    }

    #[test]
    fn todo_lines_skips_empty_and_marker_only() {
        let text = "\n   \n-   \n3.\nreal work";
        assert_eq!(parse_todo_lines(text), vec!["real work"]);
    }

    #[test]
    fn todo_lines_keeps_digit_words_intact() {
        // No marker: digits not directly followed by '.' / ')' stay untouched.
        assert_eq!(parse_todo_lines("3D model export\nv1.2 upgrade"), vec!["3D model export", "v1.2 upgrade"]);
    }

    #[test]
    fn todo_lines_empty_input() {
        assert!(parse_todo_lines("").is_empty());
        assert!(parse_todo_lines("\n  \n").is_empty());
    }
}
