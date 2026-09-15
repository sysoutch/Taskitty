use serde::{Deserialize, Serialize};

/// One row of the monthly calendar view: a card's dated fields plus the board
/// and list it lives in. Transient DTO built by `query::calendar_tasks`
/// (Unity draws the same data from `UR_TkTask.StartDate` / `DueDateTime`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarTask {
    pub id: i64,
    pub board_id: i64,

    #[serde(skip_serializing_if = "String::is_empty")]
    pub board_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub list_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,

    /// Card color (hex); only meaningful when `has_color` is true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub has_color: bool,

    pub done: bool,

    /// True for rows synthesized from a card's recurrence rule (one per
    /// occurrence inside the requested range). Such chips are read-only:
    /// dragging one would rewrite the card's real date, so the frontend must
    /// not attach drag handlers to them.
    pub is_occurrence: bool,

    /// True for rows synthesized from a milestone's due date (task 84) — the
    /// row represents a [`crate::Milestone`] deadline, not a card: it has no
    /// board or list of its own (`board_name` carries the category name
    /// instead), is never drag-reschedulable, and clicking it must not open a
    /// card editor.
    pub is_milestone: bool,

    /// C# `hasStartDate` + `startDate` — drawn as a "start" chip on the day.
    pub has_start_date: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_datetime: Option<String>,

    /// C# `hasDueDate` + `dueDateTime` — drawn as a "due" chip on the day.
    pub has_due_date: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_datetime: Option<String>,

    /// C# `addedDateTime` — drawn as an "added" chip when that field is enabled in the calendar filter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added_datetime: Option<String>,

    /// C# `doneDateTime`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_datetime: Option<String>,

    /// C# `releasedDateTime`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released_datetime: Option<String>,
}