//! Graphify `graph.json` export of a [`taskitty_model::ConnectionGraph`].
//!
//! Graphify (github.com/Graphify-Labs/graphify) reads NetworkX node-link JSON
//! with a `links` array. Its validator only knows the node `file_type`s `code`,
//! `document`, `paper` and `image`, so every Taskitty item is a `document` and
//! its real kind travels in the extra `taskitty_kind` field. Everything here is
//! read from stored data, so every edge is `EXTRACTED`.

use serde_json::{json, Value};
use taskitty_model::{ConnectionGraph, EdgeKind, NodeKind};

/// Graphify's HTML viewer refuses larger graphs; the export caps to this.
pub const GRAPHIFY_MAX_NODES: u32 = 5000;
/// Graphify `file_type` for every Taskitty item (its closest fitting type).
const FILE_TYPE: &str = "document";
/// Read from stored data, never guessed.
const CONFIDENCE: &str = "EXTRACTED";
const CONFIDENCE_SCORE: f64 = 1.0;

fn source_file(key: &str) -> String {
    // Keys are `<kind>:<id>`; Graphify wants something file-like.
    format!("taskitty://{}", key.replacen(':', "/", 1))
}

/// Graphify relation name of an edge kind.
pub fn relation(kind: EdgeKind) -> &'static str {
    match kind {
        EdgeKind::Ref => "references",
        EdgeKind::Blocks => "blocks",
        EdgeKind::Related => "related_to",
        EdgeKind::Parent => "parent_of",
        EdgeKind::FollowUp => "follow_up_of",
        EdgeKind::Tag => "tagged",
        EdgeKind::Milestone => "in_milestone",
        EdgeKind::Member => "assigned_to",
        EdgeKind::Board => "on_board",
    }
}

/// Serializes `graph` as Graphify node-link JSON. `version` is the workspace
/// release version, recorded in the `graph` metadata.
pub fn to_graphify(graph: &ConnectionGraph, version: &str) -> Value {
    let nodes: Vec<Value> = graph
        .nodes
        .iter()
        .map(|n| {
            let label = if n.kind == NodeKind::Task { format!("#{} {}", n.ref_id, n.label) } else { n.label.clone() };
            json!({
                "id": n.key,
                "label": label,
                "file_type": FILE_TYPE,
                "source_file": source_file(&n.key),
                "community": n.board_id,
                "taskitty_kind": n.kind.key_prefix(),
                "state": n.state,
                "due": n.due,
                "color": n.color,
            })
        })
        .collect();
    let links: Vec<Value> = graph
        .edges
        .iter()
        .map(|e| {
            json!({
                "source": e.from,
                "target": e.to,
                "relation": relation(e.kind),
                "confidence": CONFIDENCE,
                "confidence_score": CONFIDENCE_SCORE,
                "source_file": source_file(&e.from),
            })
        })
        .collect();
    json!({
        "directed": true,
        "multigraph": false,
        "graph": { "generator": "taskitty", "taskitty_version": version, "truncated": graph.truncated, "total_tasks": graph.total_tasks },
        "nodes": nodes,
        "links": links,
        "hyperedges": [],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::collections::HashSet;
    use taskitty_model::{ConnectionGraph, EdgeKind, GraphEdge, GraphNode, NodeKind, TaskState};

    fn node(key: &str, kind: NodeKind, id: i64, label: &str, board: Option<i64>) -> GraphNode {
        GraphNode {
            key: key.into(),
            kind,
            ref_id: id,
            label: label.into(),
            board_id: board,
            state: (kind == NodeKind::Task).then_some(TaskState::Doing),
            due: None,
            color: None,
            degree: 1,
        }
    }

    fn edge(from: &str, to: &str, kind: EdgeKind) -> GraphEdge {
        GraphEdge { from: from.into(), to: to.into(), kind }
    }

    fn sample() -> ConnectionGraph {
        ConnectionGraph {
            nodes: vec![
                node("task:1", NodeKind::Task, 1, "Write docs", Some(3)),
                node("task:2", NodeKind::Task, 2, "Ship", Some(3)),
                node("tag:5", NodeKind::Tag, 5, "UI", Some(3)),
                node("milestone:7", NodeKind::Milestone, 7, "0.9", None),
                node("member:1", NodeKind::Member, 1, "Rainer", None),
                node("board:3", NodeKind::Board, 3, "General", Some(3)),
            ],
            edges: vec![
                edge("task:1", "task:2", EdgeKind::Ref),
                edge("task:1", "task:2", EdgeKind::Blocks),
                edge("task:1", "task:2", EdgeKind::Related),
                edge("task:1", "task:2", EdgeKind::Parent),
                edge("task:2", "task:1", EdgeKind::FollowUp),
                edge("task:1", "tag:5", EdgeKind::Tag),
                edge("task:1", "milestone:7", EdgeKind::Milestone),
                edge("task:1", "member:1", EdgeKind::Member),
                edge("task:1", "board:3", EdgeKind::Board),
            ],
            truncated: false,
            total_tasks: 2,
        }
    }

    /// The checks of Graphify's `validate.py`, ported.
    fn graphify_errors(doc: &Value) -> Vec<String> {
        let mut errors = vec![];
        let nodes = doc["nodes"].as_array().expect("nodes array");
        let links = doc["links"].as_array().expect("links array");
        let mut ids = HashSet::new();
        for n in nodes {
            for field in ["id", "label", "file_type", "source_file"] {
                if n.get(field).is_none() {
                    errors.push(format!("node missing {field}: {n}"));
                }
            }
            if !matches!(n["file_type"].as_str(), Some("code" | "document" | "paper" | "image")) {
                errors.push(format!("invalid file_type: {n}"));
            }
            ids.insert(n["id"].as_str().unwrap_or_default().to_string());
        }
        for l in links {
            for field in ["source", "target", "relation", "confidence", "source_file"] {
                if l.get(field).is_none() {
                    errors.push(format!("link missing {field}: {l}"));
                }
            }
            if !matches!(l["confidence"].as_str(), Some("EXTRACTED" | "INFERRED" | "AMBIGUOUS")) {
                errors.push(format!("invalid confidence: {l}"));
            }
            for end in ["source", "target"] {
                if !ids.contains(l[end].as_str().unwrap_or_default()) {
                    errors.push(format!("link {end} is not a node: {l}"));
                }
            }
        }
        errors
    }

    #[test]
    fn graphify_matches_validator_rules() {
        let doc = to_graphify(&sample(), "1.2.3");
        assert_eq!(graphify_errors(&doc), Vec::<String>::new());
        assert_eq!(doc["directed"], true);
        assert_eq!(doc["multigraph"], false);
        assert_eq!(doc["hyperedges"], serde_json::json!([]));
        assert_eq!(doc["graph"]["generator"], "taskitty");
        assert_eq!(doc["graph"]["taskitty_version"], "1.2.3");
    }

    #[test]
    fn graphify_node_fields() {
        let doc = to_graphify(&sample(), "0.1.0");
        let task = &doc["nodes"][0];
        assert_eq!(task["id"], "task:1");
        assert_eq!(task["label"], "#1 Write docs");
        assert_eq!(task["file_type"], "document");
        assert_eq!(task["source_file"], "taskitty://task/1");
        assert_eq!(task["community"], 3);
        assert_eq!(task["taskitty_kind"], "task");
        assert_eq!(task["state"], "doing");
        let tag = &doc["nodes"][2];
        assert_eq!(tag["label"], "UI");
        assert_eq!(tag["taskitty_kind"], "tag");
        assert_eq!(doc["nodes"][3]["community"], Value::Null);
    }

    #[test]
    fn graphify_relation_names() {
        let doc = to_graphify(&sample(), "0.1.0");
        let relations: Vec<&str> = doc["links"].as_array().unwrap().iter().map(|l| l["relation"].as_str().unwrap()).collect();
        assert_eq!(
            relations,
            vec!["references", "blocks", "related_to", "parent_of", "follow_up_of", "tagged", "in_milestone", "assigned_to", "on_board"]
        );
        let first = &doc["links"][0];
        assert_eq!(first["confidence"], "EXTRACTED");
        assert_eq!(first["confidence_score"], 1.0);
        assert_eq!(first["source_file"], "taskitty://task/1");
    }
}
