use serde::{Deserialize, Serialize};

/// A free-form note (`note` table). Mirrors `UR_TkNote`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    pub id: i64,

    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Markdown content.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}
