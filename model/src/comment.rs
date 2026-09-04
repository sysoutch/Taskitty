use serde::{Deserialize, Serialize};

/// A comment on a card (`comment` table). Mirrors `UR_TkComment`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Comment {
    pub id: i64,

    /// C# `trelloCommentId`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trello_comment_id: Option<String>,
    /// C# `cardId`.
    pub card_id: i64,
    /// Member id of the author (NULL allowed).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author_id: Option<i64>,

    #[serde(default)]
    pub message: String,

    /// ISO-8601 UTC.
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

    // --- Transient (not a column) ------------------------------------------
    /// Author's display name; filled in when the board is loaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author_name: Option<String>,
}
