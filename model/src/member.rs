use serde::{Deserialize, Serialize};

/// A board member / user (`member` table). Mirrors `UR_TkMember`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Member {
    pub id: i64,

    /// C# `trelloMemberId`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trello_member_id: Option<String>,

    #[serde(default)]
    pub name: String,
    /// Short bio / role description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,

    // --- BLOB (not fetched while loading boards in v0.1) -------------------
    /// Avatar image bytes (`avatar` BLOB column).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<Vec<u8>>,
}
