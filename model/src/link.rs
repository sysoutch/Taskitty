//! Explicit task-to-task links (`card_link` table): what blocks what, parent
//! and child tasks, related tasks, and follow-ups created from a reflection.

use serde::{Deserialize, Serialize};

/// How two tasks are linked. Stored lowercase in `card_link.kind`.
/// Direction: `from` blocks / is parent of / is a follow-up of `to`;
/// `related` has no direction and is stored with `from < to`.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[serde(rename_all = "snake_case")]
pub enum TaskLinkKind {
    Blocks,
    Related,
    Parent,
    FollowUp,
}

impl TaskLinkKind {
    pub const ALL: [TaskLinkKind; 4] = [Self::Blocks, Self::Related, Self::Parent, Self::FollowUp];

    /// The value stored in `card_link.kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blocks => "blocks",
            Self::Related => "related",
            Self::Parent => "parent",
            Self::FollowUp => "follow_up",
        }
    }

    /// Parses a stored or user-typed kind (case-insensitive).
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str().eq_ignore_ascii_case(value.trim()))
    }

    /// Whether the link reads differently from each end (all but `related`).
    pub fn is_directed(self) -> bool {
        self != Self::Related
    }
}

/// One link as seen from a given task: `outgoing` is true when that task is
/// the link's `from` end; `other_*` describe the task at the opposite end.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct TaskLink {
    pub id: i64,
    pub from_card_id: i64,
    pub to_card_id: i64,
    pub kind: TaskLinkKind,
    pub added_datetime: Option<String>,
    pub other_id: i64,
    pub other_name: String,
    pub other_done: bool,
    /// The other task, its list or its board is in the trash: the link is
    /// left out of the graph but shown (and removable) in the Links card.
    #[serde(default)]
    pub other_trashed: bool,
    pub outgoing: bool,
}

/// A task named in a `#tk:task` reference (see [`TaskMentions`]).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct MentionRef {
    pub id: i64,
    pub name: String,
    pub done: bool,
}

/// Implicit links of one task: tasks its description/comments reference, and
/// tasks whose description/comments reference it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct TaskMentions {
    pub mentions: Vec<MentionRef>,
    pub mentioned_in: Vec<MentionRef>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_kind_round_trips_through_its_stored_string() {
        for kind in TaskLinkKind::ALL {
            assert_eq!(TaskLinkKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(TaskLinkKind::FollowUp.as_str(), "follow_up");
        assert_eq!(TaskLinkKind::parse("BLOCKS"), Some(TaskLinkKind::Blocks));
        assert_eq!(TaskLinkKind::parse("depends"), None);
    }

    #[test]
    fn link_kind_serializes_snake_case() {
        assert_eq!(serde_json::to_string(&TaskLinkKind::FollowUp).unwrap(), "\"follow_up\"");
    }
}
