use serde::{Deserialize, Serialize};

use crate::tag::Tag;

/// The compact, workspace-wide task snapshot used by Project Outlook.
/// It mirrors the fields read by Unity's `UR_TkOutlookEditorWindow` without
/// loading card descriptions, comments, checklists, or attachments.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutlookTask {
    pub id: i64,
    pub board_id: i64,
    pub board_name: String,
    pub list_id: i64,
    pub list_name: String,
    pub name: String,
    pub hidden: bool,
    pub list_hidden: bool,
    pub done: bool,
    pub doing: bool,
    pub on_hold: bool,
    pub added_datetime: String,
    pub tags: Vec<Tag>,
    /// Display names of the workspace members assigned to this card. Used by
    /// the per-assignee workload breakdown; empty for unassigned cards.
    #[serde(default)]
    pub members: Vec<String>,
}
