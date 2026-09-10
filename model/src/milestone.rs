use serde::{Deserialize, Serialize};

/// A milestone (`milestone` table). Mirrors `UR_TkMilestone`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Milestone {
    pub id: i64,

    /// C# `categoryId` (a [`MilestoneCategory`]).
    pub category_id: i64,

    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,

    /// C# `hasDueDate` + `dueDateTime`.
    pub has_due_date: bool,
    /// ISO-8601 UTC or None.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_datetime: Option<String>,
    pub done: bool,

    // --- Transient (join table) ---------------------------------------------
    /// Cards linked via `card_milestone`; kept empty in the v0.1 IPC payload.
    pub tasks: Vec<crate::Task>,
    /// Linked cards / of those how many are done (computed on load; mirrors
    /// Unity's `milestone.Tasks.Count` / done count used by the progress bar).
    #[serde(default)]
    pub task_count: i64,
    #[serde(default)]
    pub done_task_count: i64,
}

/// A milestone category (`milestonecategory` table). Mirrors
/// `UR_TkMilestoneCategory`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MilestoneCategory {
    pub id: i64,

    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Hex color; only meaningful when `has_color` is true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub has_color: bool,

    // --- Transient (not a column) -------------------------------------------
    /// Milestones of this category in display order (computed on load).
    pub milestones: Vec<Milestone>,
}

/// One milestone entry inside a default-milestone template file
/// (`frontend/res/templates/milestones/*.json`). The frontend parses the
/// embedded JSON and hands these to `import_milestones` (Serialize is needed
/// for the Tauri IPC argument).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplateMilestone {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default = "template_default_order")]
    pub order: i64,
}

/// One category inside a default-milestone template file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplateCategory {
    pub name: String,
    #[serde(default)]
    pub milestones: Vec<TemplateMilestone>,
}

fn template_default_order() -> i64 { 0 }
