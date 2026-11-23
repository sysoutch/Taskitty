//! The Connections graph: one workspace's tasks plus the tags, milestones,
//! members and boards they hang on, and every edge between them. Built by the
//! backend (`src-tauri/src/graph.rs`), drawn by the Connections view and
//! exported as Graphify `graph.json`.

use serde::{Deserialize, Serialize};

/// Most task nodes the view asks for by default; past this the most-connected
/// tasks are kept and the graph says it was truncated.
pub const DEFAULT_MAX_NODES: u32 = 400;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Task,
    Tag,
    Milestone,
    Member,
    Board,
}

impl NodeKind {
    pub const ALL: [NodeKind; 5] = [Self::Task, Self::Tag, Self::Milestone, Self::Member, Self::Board];

    /// Prefix of the node key (`task:12`) and of the Graphify `source_file`.
    pub fn key_prefix(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::Tag => "tag",
            Self::Milestone => "milestone",
            Self::Member => "member",
            Self::Board => "board",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    /// `#tk:task:<id>` written in a description or comment (from the writer).
    Ref,
    Blocks,
    Related,
    Parent,
    FollowUp,
    /// Hub edges: task → its tag / milestone / member / board.
    Tag,
    Milestone,
    Member,
    Board,
}

impl EdgeKind {
    /// Whether the edge points somewhere (drawn with an arrowhead).
    pub fn is_directed(self) -> bool {
        matches!(self, Self::Ref | Self::Blocks | Self::Parent | Self::FollowUp)
    }

    /// Task-to-task edges, as opposed to hub edges.
    pub fn is_task_link(self) -> bool {
        matches!(self, Self::Ref | Self::Blocks | Self::Related | Self::Parent | Self::FollowUp)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Todo,
    Doing,
    OnHold,
    Done,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct GraphNode {
    /// Stable key, e.g. `task:12`, `tag:5`.
    pub key: String,
    pub kind: NodeKind,
    /// Database id of the task/tag/milestone/member/board.
    pub ref_id: i64,
    pub label: String,
    /// Board of a task or tag; the board itself for board nodes.
    pub board_id: Option<i64>,
    pub state: Option<TaskState>,
    pub due: Option<String>,
    /// Tag colour, list colour or milestone category colour when set.
    pub color: Option<String>,
    /// Number of edges touching the node within the returned graph.
    pub degree: u32,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub kind: EdgeKind,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct ConnectionGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    /// More tasks matched than `max_nodes`; only the most connected were kept.
    pub truncated: bool,
    /// Tasks matching the filter before the cap.
    pub total_tasks: u32,
}

/// What to include. Empty lists mean "no restriction"; `from`/`to` are
/// `YYYY-MM-DD` and match a task added or due on a day inside the range.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct GraphFilter {
    pub board_ids: Vec<i64>,
    pub tag_ids: Vec<i64>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub node_kinds: Vec<NodeKind>,
    pub hide_done: bool,
    /// Only tasks with at least one task-to-task edge (a reference or link).
    pub linked_only: bool,
    pub max_nodes: Option<u32>,
}

impl GraphFilter {
    pub fn includes(&self, kind: NodeKind) -> bool {
        kind == NodeKind::Task || self.node_kinds.is_empty() || self.node_kinds.contains(&kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_defaults_from_empty_json() {
        let filter: GraphFilter = serde_json::from_str("{}").unwrap();
        assert_eq!(filter, GraphFilter::default());
        assert!(filter.includes(NodeKind::Member));
    }

    #[test]
    fn tasks_are_always_included() {
        let filter = GraphFilter { node_kinds: vec![NodeKind::Tag], ..Default::default() };
        assert!(filter.includes(NodeKind::Task));
        assert!(filter.includes(NodeKind::Tag));
        assert!(!filter.includes(NodeKind::Member));
    }

    #[test]
    fn kinds_serialize_snake_case() {
        assert_eq!(serde_json::to_string(&EdgeKind::FollowUp).unwrap(), "\"follow_up\"");
        assert_eq!(serde_json::to_string(&TaskState::OnHold).unwrap(), "\"on_hold\"");
    }
}
