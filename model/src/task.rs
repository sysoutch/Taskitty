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
    /// The card's completion note: the latest comment added at or after
    /// `done_datetime`. Mirrors the Progress Report done-message convention
    /// (see `get_report_tasks` in src-tauri/src/query.rs), so every UI surface
    /// highlights exactly the comment reports use. `None` when the card was
    /// never marked done or no such comment exists.
    pub fn completion_note(&self) -> Option<&Comment> {
        let done_at = self.done_datetime.as_deref().filter(|value| !value.is_empty())?;
        self.comments
            .iter()
            .filter(|comment| comment.added_datetime.as_str() >= done_at)
            .max_by(|a, b| a.added_datetime.cmp(&b.added_datetime).then(a.id.cmp(&b.id)))
    }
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
}
