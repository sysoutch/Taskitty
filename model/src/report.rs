use serde::{Deserialize, Serialize};

use crate::milestone::Milestone;
use crate::tag::Tag;

/// One row feeding the progress report / changelog / roadmap generator
/// (Unity's `UR_TkProgressReport` inputs): a card plus its board/list names and
/// tags. Transient DTO built by `query::get_report_tasks`; not a table itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportTask {
    pub id: i64,
    pub board_id: i64,

    #[serde(skip_serializing_if = "String::is_empty")]
    pub board_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub list_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The card's completion note (see `Task::completion_note`): latest post-done
    /// comment, falling back to the latest pre-done comment when none exists.
    pub done_message: Option<String>,

    /// C# `description`.
    #[serde(default)]
    pub description: Option<String>,

    pub hidden: bool,
    /// Whether the card's containing list is hidden. Transient report data.
    pub list_hidden: bool,
    /// C# `done` (finished).
    pub done: bool,
    /// C# `released` (shipped in a version).
    pub released: bool,
    /// C# `coverAttachmentId` — when set, the report preview may show the card's cover image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_attachment_id: Option<i64>,

    /// ISO-8601 UTC or None.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added_datetime: Option<String>,
    /// ISO-8601 UTC, stamped when the task was marked done (roadmap months).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_datetime: Option<String>,
    /// ISO-8601 UTC, stamped when the task was marked released.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released_datetime: Option<String>,

    // --- Versions ------------------------------------------------------------
    /// C# `doneInVersion` (e.g. `"v0.18"`); the report groups by this string.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_in_version: Option<String>,
    /// C# `releasedInVersion`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released_in_version: Option<String>,

    // --- Transient (join table) ---------------------------------------------
    pub tags: Vec<Tag>,
    /// Milestones linked via `card_milestone` (id + name only; transient).
    #[serde(default)]
    pub milestones: Vec<Milestone>,
}
