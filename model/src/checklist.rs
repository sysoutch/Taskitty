use serde::{Deserialize, Serialize};

/// A checklist (`checklist` table). Mirrors `UR_TkChecklist`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Checklist {
    pub id: i64,

    /// C# `trelloCheckListId`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trello_checklist_id: Option<String>,
    /// C# `cardId`.
    pub card_id: i64,
    /// Display order within the card (dense, 0-based).
    pub position: i64,

    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,

    // --- Transient ---------------------------------------------------------
    pub todos: Vec<Todo>,
}

/// A single checklist item (`todo` table). Mirrors `UR_TkTodo`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Todo {
    pub id: i64,

    /// C# `checklistId`.
    pub checklist_id: i64,
    /// Display order within the checklist (dense, 0-based).
    pub position: i64,

    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub done: bool,
}
