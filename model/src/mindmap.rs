use serde::{Deserialize, Serialize};

/// A mind map thought (`mindmap_thought` table). Rust-only extension — Unity's
/// Taskitty has no mind map surface, so there is no C# class to mirror.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MindMapThought {
    pub id: i64,

    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Free-form supporting detail.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}
