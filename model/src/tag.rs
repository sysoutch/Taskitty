use serde::{Deserialize, Serialize};

/// A tag/label (`tag` table). Mirrors `UR_TkTag`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tag {
    pub id: i64,

    /// C# `boardId`.
    pub board_id: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Hex color; only meaningful when `has_color` is true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub has_color: bool,

    // --- C# estimated-completion-duration settings carried on the tag -------
    /// C# `UseEstimatedCompletionDuration`.
    pub use_estimated_completion_duration: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_estimated_completion_time_unit: Option<String>,
    pub min_estimated_completion_time: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_estimated_completion_time_unit: Option<String>,
    pub max_estimated_completion_time: f64,

    // --- Trello sync (not ported yet) ---------------------------------------
    /// C# `trelloTagId`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trello_tag_id: Option<String>,
}
