use serde::{Deserialize, Serialize};

use crate::task::Task;

/// A kanban column (`list` table). Mirrors `UR_TkList`.
///
/// The nested `tasks` vector is transient: populated when a board is loaded,
/// ignored on save.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct List {
    pub id: i64,

    /// C# `trelloListId`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trello_list_id: Option<String>,
    /// C# `boardId`.
    pub board_id: i64,
    /// Display order within the board (dense, 0-based).
    pub position: i64,

    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Hex color; only meaningful when `has_color` is true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub has_color: bool,
    /// C# `hidden` (hides the tasks inside the column).
    pub hidden: bool,

    // --- Transient (not a column) ------------------------------------------
    pub tasks: Vec<Task>,
    /// Total number of non-deleted tasks in this list, from `COUNT(*)`.
    /// Authoritative even when `tasks` holds only one page (lazy load) or is
    /// empty (board metadata loads). Populated by the board/list queries.
    #[serde(default)]
    pub task_total: i64,
    /// How many of those tasks pass the card filter a page was requested with
    /// (board filter / list search). `None` for unfiltered loads; when set, page
    /// offsets index the *matching* tasks, not raw list positions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_total: Option<i64>,
}
