use serde::{Deserialize, Serialize};

/// A persisted flow chart document (`flow_chart` table). Rust-only extension —
/// Unity's Taskitty has no flow chart surface, so there is no C# class to mirror.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FlowChart {
    pub id: i64,

    /// Document title (the editable header input of the Flow chart view).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Serialized `{nodes, edges, groups}` payload (JSON string).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
}
