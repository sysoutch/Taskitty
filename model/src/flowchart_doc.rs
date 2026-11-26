//! The Flow chart view's document: the `{nodes, edges, groups}` payload stored
//! as JSON in `flow_chart.document`, shared by the view (frontend) and the
//! automation API so both always agree on its shape.
//!
//! The view parses the stored payload strictly (every field present), so
//! anything written from outside goes through [`FlowDraft::finish`]: it fills
//! the optional fields with the view's own defaults, checks every reference
//! and lays out nodes that came without a position.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

/// Card size the view draws (`.flow-card` in main.css); edges attach at the
/// middle of a card's left and right edge.
pub const NODE_WIDTH: f64 = 210.0;
pub const NODE_HEIGHT: f64 = 108.0;

/// Connection routes the view knows how to draw.
pub const ROUTE_CURVE: &str = "curve";
pub const ROUTE_ORTHOGONAL: &str = "orthogonal";
pub const ROUTES: [&str; 2] = [ROUTE_CURVE, ROUTE_ORTHOGONAL];

/// The view's palette (sidebar "Add component" buttons): kind, icon, accent.
/// A node of one of these kinds without its own icon/color gets the palette's.
pub const PALETTE: [(&str, &str, &str); 7] = [
    ("Service", "◆", "#8c78ff"),
    ("Database", "▱", "#f4bc5b"),
    ("Queue", "⇢", "#ff7f72"),
    ("Worker", "⚙", "#43c998"),
    ("Interface", "◫", "#35c8dd"),
    ("Cloud", "☁", "#6fa8ff"),
    ("Note", "✦", "#f4bc5b"),
];
/// Kind (and so icon and accent) of a node that names none.
pub const DEFAULT_KIND: &str = "Service";
/// Accent of a group that names none (the view's "New group" color).
pub const DEFAULT_GROUP_COLOR: &str = "#8c78ff";

/// Auto layout: where the first column starts (the demo document's first
/// card) and the distance between columns and rows, card size plus a gap
/// wide enough for an edge label.
pub const LAYOUT_ORIGIN_X: f64 = 115.0;
pub const LAYOUT_ORIGIN_Y: f64 = 175.0;
pub const COLUMN_GAP: f64 = NODE_WIDTH + 90.0;
pub const ROW_GAP: f64 = NODE_HEIGHT + 42.0;
/// Space between the explicitly placed nodes and auto-placed ones below them.
pub const AUTO_BLOCK_GAP: f64 = 80.0;

/// Padding of a group fitted around its nodes (`nodeIds`); the top is deeper
/// so the group title clears the first card, as in the demo document.
pub const GROUP_PAD_SIDE: f64 = 45.0;
pub const GROUP_PAD_TOP: f64 = 70.0;
pub const GROUP_PAD_BOTTOM: f64 = 45.0;
/// Row distance of the auto layout when groups frame nodes: room for one
/// frame's bottom padding plus the next frame's title band, so a fitted frame
/// never cuts into a card of the row above or below.
pub const FRAMED_ROW_GAP: f64 = NODE_HEIGHT + GROUP_PAD_TOP + GROUP_PAD_BOTTOM;

/// Limits that keep one document reasonable to draw and store.
pub const MAX_NODES: usize = 500;
pub const MAX_EDGES: usize = 2000;
pub const MAX_GROUPS: usize = 100;
pub const MAX_TEXT_CHARS: usize = 2000;
/// Coordinates must stay on a canvas a person can still scroll to.
pub const MAX_COORDINATE: f64 = 100_000.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowNode {
    pub id: u32,
    /// Top-left corner of the card on the canvas.
    pub x: f64,
    pub y: f64,
    pub title: String,
    pub subtitle: String,
    pub details: String,
    pub kind: String,
    pub color: String,
    pub icon: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowEdge {
    pub id: u32,
    pub from: u32,
    pub to: u32,
    pub label: String,
    /// `curve` or `orthogonal`.
    pub route: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowGroup {
    pub id: u32,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub title: String,
    pub color: String,
}

/// The stored payload (`flow_chart.document`). The title lives in its own
/// column.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlowPayload {
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<FlowEdge>,
    pub groups: Vec<FlowGroup>,
}

/// A node as an agent writes it: only `id` and `title` are needed.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FlowNodeDraft {
    pub id: Option<u32>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub details: Option<String>,
    pub kind: Option<String>,
    pub color: Option<String>,
    pub icon: Option<String>,
}

/// An edge as an agent writes it: `from` and `to` are node ids.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FlowEdgeDraft {
    pub id: Option<u32>,
    pub from: Option<u32>,
    pub to: Option<u32>,
    pub label: Option<String>,
    pub route: Option<String>,
}

/// A group as an agent writes it: a rectangle (`x`, `y`, `w`, `h`) or the
/// nodes it should frame (`nodeIds`), fitted after layout.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FlowGroupDraft {
    pub id: Option<u32>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub w: Option<f64>,
    pub h: Option<f64>,
    pub title: Option<String>,
    pub color: Option<String>,
    #[serde(rename = "nodeIds", alias = "node_ids")]
    pub node_ids: Vec<u32>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FlowDraft {
    pub nodes: Vec<FlowNodeDraft>,
    pub edges: Vec<FlowEdgeDraft>,
    pub groups: Vec<FlowGroupDraft>,
}

/// A finished payload plus how many nodes the auto layout placed.
#[derive(Debug, Clone, PartialEq)]
pub struct FinishedFlow {
    pub payload: FlowPayload,
    pub auto_placed: usize,
}

fn palette_for(kind: &str) -> Option<(&'static str, &'static str)> {
    PALETTE.iter().find(|(name, _, _)| name.eq_ignore_ascii_case(kind)).map(|(_, icon, color)| (*icon, *color))
}

/// `#rrggbb`, the only form the view's color picker accepts.
pub fn is_hex_color(value: &str) -> bool {
    value.len() == 7 && value.starts_with('#') && value[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn text(value: Option<String>, field: &str, fallback: &str) -> Result<String, String> {
    let value = value.map(|v| v.trim().to_string()).unwrap_or_else(|| fallback.to_string());
    if value.chars().count() > MAX_TEXT_CHARS {
        return Err(format!("{field} is longer than {MAX_TEXT_CHARS} characters"));
    }
    Ok(value)
}

fn color(value: Option<String>, field: &str, fallback: &str) -> Result<String, String> {
    match value.map(|v| v.trim().to_ascii_lowercase()) {
        None => Ok(fallback.to_string()),
        Some(v) if is_hex_color(&v) => Ok(v),
        Some(v) => Err(format!("{field} must be a #rrggbb color, got {v:?}")),
    }
}

fn coordinate(value: f64, field: &str) -> Result<f64, String> {
    if !value.is_finite() || value.abs() > MAX_COORDINATE {
        return Err(format!("{field} must be a number between -{MAX_COORDINATE} and {MAX_COORDINATE}"));
    }
    Ok(value)
}

impl FlowDraft {
    /// Validates the draft and turns it into the payload the view stores:
    /// defaults filled, references checked, unplaced nodes laid out left to
    /// right along the edges, `nodeIds` groups fitted around their nodes.
    pub fn finish(self) -> Result<FinishedFlow, String> {
        if self.nodes.len() > MAX_NODES { return Err(format!("at most {MAX_NODES} nodes")); }
        if self.edges.len() > MAX_EDGES { return Err(format!("at most {MAX_EDGES} edges")); }
        if self.groups.len() > MAX_GROUPS { return Err(format!("at most {MAX_GROUPS} groups")); }
        let row_gap = if self.groups.iter().any(|g| !g.node_ids.is_empty()) { FRAMED_ROW_GAP } else { ROW_GAP };

        let mut nodes = Vec::with_capacity(self.nodes.len());
        let mut unplaced = Vec::new();
        let mut node_ids = HashSet::new();
        for (index, draft) in self.nodes.into_iter().enumerate() {
            let at = format!("nodes[{index}]");
            let id = draft.id.filter(|id| *id > 0).ok_or_else(|| format!("{at}.id is required: a positive whole number that edges use in from/to"))?;
            if !node_ids.insert(id) { return Err(format!("{at}.id {id} is used twice")); }
            let title = text(draft.title, &format!("{at}.title"), "")?;
            if title.is_empty() { return Err(format!("{at}.title is required")); }
            let kind = text(draft.kind, &format!("{at}.kind"), DEFAULT_KIND)?;
            let kind = if kind.is_empty() { DEFAULT_KIND.to_string() } else { kind };
            let (palette_icon, palette_color) = palette_for(&kind).or_else(|| palette_for(DEFAULT_KIND)).unwrap_or(("◆", "#8c78ff"));
            let (x, y) = match (draft.x, draft.y) {
                (Some(x), Some(y)) => (coordinate(x, &format!("{at}.x"))?, coordinate(y, &format!("{at}.y"))?),
                (None, None) => { unplaced.push(nodes.len()); (0.0, 0.0) }
                _ => return Err(format!("{at}: give both x and y, or neither for auto layout")),
            };
            nodes.push(FlowNode {
                id, x, y, title,
                subtitle: text(draft.subtitle, &format!("{at}.subtitle"), "")?,
                details: text(draft.details, &format!("{at}.details"), "")?,
                icon: { let icon = text(draft.icon, &format!("{at}.icon"), palette_icon)?; if icon.is_empty() { palette_icon.to_string() } else { icon } },
                color: color(draft.color, &format!("{at}.color"), palette_color)?,
                kind,
            });
        }

        let mut edges = Vec::with_capacity(self.edges.len());
        let mut next_edge = self.edges.iter().filter_map(|e| e.id).max().unwrap_or(0) + 1;
        let mut edge_ids = HashSet::new();
        for (index, draft) in self.edges.into_iter().enumerate() {
            let at = format!("edges[{index}]");
            let id = match draft.id {
                Some(0) => return Err(format!("{at}.id must be positive")),
                Some(id) => id,
                None => { next_edge += 1; next_edge - 1 }
            };
            if !edge_ids.insert(id) { return Err(format!("{at}.id {id} is used twice")); }
            let from = draft.from.ok_or_else(|| format!("{at}.from (a node id) is required"))?;
            let to = draft.to.ok_or_else(|| format!("{at}.to (a node id) is required"))?;
            for (end, node) in [("from", from), ("to", to)] {
                if !node_ids.contains(&node) { return Err(format!("{at}.{end} {node} is not a node id")); }
            }
            if from == to { return Err(format!("{at} connects node {from} to itself")); }
            let route = text(draft.route, &format!("{at}.route"), ROUTE_CURVE)?.to_ascii_lowercase();
            if !ROUTES.contains(&route.as_str()) { return Err(format!("{at}.route must be one of {ROUTES:?}")); }
            edges.push(FlowEdge { id, from, to, label: text(draft.label, &format!("{at}.label"), "")?, route });
        }

        let auto_placed = unplaced.len();
        layout_unplaced(&mut nodes, &edges, &unplaced, row_gap);

        let mut groups = Vec::with_capacity(self.groups.len());
        let mut next_group = self.groups.iter().filter_map(|g| g.id).max().unwrap_or(0) + 1;
        let mut group_ids = HashSet::new();
        for (index, draft) in self.groups.into_iter().enumerate() {
            let at = format!("groups[{index}]");
            let id = match draft.id {
                Some(0) => return Err(format!("{at}.id must be positive")),
                Some(id) => id,
                None => { next_group += 1; next_group - 1 }
            };
            if !group_ids.insert(id) { return Err(format!("{at}.id {id} is used twice")); }
            let (x, y, w, h) = match (draft.x, draft.y, draft.w, draft.h, draft.node_ids.is_empty()) {
                (Some(x), Some(y), Some(w), Some(h), true) => {
                    if !(w > 0.0 && h > 0.0) { return Err(format!("{at}: w and h must be positive")); }
                    (coordinate(x, &format!("{at}.x"))?, coordinate(y, &format!("{at}.y"))?, coordinate(w, &format!("{at}.w"))?, coordinate(h, &format!("{at}.h"))?)
                }
                (None, None, None, None, false) => fit_group(&nodes, &draft.node_ids).map_err(|id| format!("{at}.nodeIds: {id} is not a node id"))?,
                _ => return Err(format!("{at}: give x, y, w and h, or nodeIds to frame those nodes (not both)")),
            };
            groups.push(FlowGroup {
                id, x, y, w, h,
                title: text(draft.title, &format!("{at}.title"), "")?,
                color: color(draft.color, &format!("{at}.color"), DEFAULT_GROUP_COLOR)?,
            });
        }

        Ok(FinishedFlow { payload: FlowPayload { nodes, edges, groups }, auto_placed })
    }
}

/// Layer of every node: the longest chain of edges leading to it, so a flow
/// reads left to right. Nodes on a cycle keep the layer reached before it.
fn layers(nodes: &[FlowNode], edges: &[FlowEdge]) -> HashMap<u32, usize> {
    let mut incoming: HashMap<u32, usize> = nodes.iter().map(|n| (n.id, 0)).collect();
    for edge in edges { *incoming.entry(edge.to).or_default() += 1; }
    let mut layer: HashMap<u32, usize> = nodes.iter().map(|n| (n.id, 0)).collect();
    // Input order keeps the result stable for equal layers.
    let mut ready: Vec<u32> = nodes.iter().filter(|n| incoming[&n.id] == 0).map(|n| n.id).collect();
    let mut index = 0;
    while index < ready.len() {
        let id = ready[index];
        index += 1;
        for edge in edges.iter().filter(|e| e.from == id) {
            let next = layer[&id] + 1;
            if layer[&edge.to] < next { layer.insert(edge.to, next); }
            let left = incoming.get_mut(&edge.to).expect("edge targets are node ids");
            *left -= 1;
            if *left == 0 { ready.push(edge.to); }
        }
    }
    layer
}

/// Places the nodes at `unplaced` in columns by layer. Within a column they
/// sit in the order of their predecessors' rows (fewer crossing edges), then
/// input order. With explicitly placed nodes present, the auto-placed block
/// goes below them so nothing overlaps. `row_gap` is [`ROW_GAP`], or
/// [`FRAMED_ROW_GAP`] when groups will be fitted around nodes.
fn layout_unplaced(nodes: &mut [FlowNode], edges: &[FlowEdge], unplaced: &[usize], row_gap: f64) {
    if unplaced.is_empty() { return; }
    let layer = layers(nodes, edges);
    let auto: HashSet<u32> = unplaced.iter().map(|i| nodes[*i].id).collect();
    let top = nodes.iter().filter(|n| !auto.contains(&n.id)).map(|n| n.y + NODE_HEIGHT + AUTO_BLOCK_GAP).fold(LAYOUT_ORIGIN_Y, f64::max);
    let mut row_of: HashMap<u32, f64> = HashMap::new();
    let max_layer = unplaced.iter().map(|i| layer[&nodes[*i].id]).max().unwrap_or(0);
    for column in 0..=max_layer {
        let mut members: Vec<(f64, usize)> = unplaced.iter().copied().filter(|i| layer[&nodes[*i].id] == column).map(|i| {
            let id = nodes[i].id;
            let rows: Vec<f64> = edges.iter().filter(|e| e.to == id).filter_map(|e| row_of.get(&e.from).copied()).collect();
            let rank = if rows.is_empty() { f64::MAX } else { rows.iter().sum::<f64>() / rows.len() as f64 };
            (rank, i)
        }).collect();
        members.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (row, (_, i)) in members.into_iter().enumerate() {
            nodes[i].x = LAYOUT_ORIGIN_X + column as f64 * COLUMN_GAP;
            nodes[i].y = top + row as f64 * row_gap;
            row_of.insert(nodes[i].id, row as f64);
        }
    }
}

/// The rectangle framing `ids` with the group padding, or the first unknown id.
fn fit_group(nodes: &[FlowNode], ids: &[u32]) -> Result<(f64, f64, f64, f64), u32> {
    let (mut left, mut top, mut right, mut bottom) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for id in ids {
        let node = nodes.iter().find(|n| n.id == *id).ok_or(*id)?;
        left = left.min(node.x);
        top = top.min(node.y);
        right = right.max(node.x + NODE_WIDTH);
        bottom = bottom.max(node.y + NODE_HEIGHT);
    }
    let (x, y) = (left - GROUP_PAD_SIDE, top - GROUP_PAD_TOP);
    Ok((x, y, right + GROUP_PAD_SIDE - x, bottom + GROUP_PAD_BOTTOM - y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(json: &str) -> FlowDraft { serde_json::from_str(json).unwrap() }

    #[test]
    fn minimal_nodes_get_the_views_defaults_and_a_left_to_right_layout() {
        let done = draft(r#"{"nodes":[{"id":1,"title":"Start"},{"id":2,"title":"Store","kind":"Database"},{"id":3,"title":"Side"}],
            "edges":[{"from":1,"to":2,"label":"writes"}]}"#).finish().unwrap();
        assert_eq!(done.auto_placed, 3);
        let [a, b, c] = &done.payload.nodes[..] else { panic!("three nodes") };
        assert_eq!((a.kind.as_str(), a.icon.as_str(), a.color.as_str()), ("Service", "◆", "#8c78ff"));
        assert_eq!((b.icon.as_str(), b.color.as_str()), ("▱", "#f4bc5b"), "palette kinds bring their own icon and accent");
        assert_eq!((a.x, a.y), (LAYOUT_ORIGIN_X, LAYOUT_ORIGIN_Y));
        assert_eq!((b.x, b.y), (LAYOUT_ORIGIN_X + COLUMN_GAP, LAYOUT_ORIGIN_Y), "a target sits one column right of its source");
        assert_eq!((c.x, c.y), (LAYOUT_ORIGIN_X, LAYOUT_ORIGIN_Y + ROW_GAP), "an unconnected node takes the next free row");
        let edge = &done.payload.edges[0];
        assert_eq!((edge.id, edge.route.as_str(), edge.label.as_str()), (1, "curve", "writes"));
        assert!(done.payload.groups.is_empty());
    }

    #[test]
    fn longest_chain_decides_the_column_and_cycles_terminate() {
        let done = draft(r#"{"nodes":[{"id":1,"title":"a"},{"id":2,"title":"b"},{"id":3,"title":"c"},{"id":4,"title":"d"},{"id":5,"title":"e"}],
            "edges":[{"from":1,"to":2},{"from":2,"to":3},{"from":1,"to":3},{"from":4,"to":5},{"from":5,"to":4}]}"#).finish().unwrap();
        let x = |id: u32| done.payload.nodes.iter().find(|n| n.id == id).unwrap().x;
        assert_eq!(x(3), LAYOUT_ORIGIN_X + 2.0 * COLUMN_GAP, "1→2→3 is longer than 1→3");
        assert!(x(4).is_finite() && x(5).is_finite());
    }

    #[test]
    fn fitted_groups_never_cut_into_cards_of_another_row() {
        let done = draft(r#"{"nodes":[{"id":1,"title":"a"},{"id":2,"title":"b"},{"id":3,"title":"c"}],
            "edges":[{"from":1,"to":2},{"from":1,"to":3}],"groups":[{"title":"TOP","nodeIds":[2]}]}"#).finish().unwrap();
        let frame = &done.payload.groups[0];
        let other = done.payload.nodes.iter().find(|n| n.id == 3).unwrap();
        assert!(frame.y + frame.h <= other.y, "the frame around node 2 ends above node 3");
    }

    #[test]
    fn placed_nodes_stay_and_auto_nodes_go_below_them() {
        let done = draft(r#"{"nodes":[{"id":1,"title":"fixed","x":400,"y":300},{"id":2,"title":"auto"}]}"#).finish().unwrap();
        assert_eq!((done.payload.nodes[0].x, done.payload.nodes[0].y), (400.0, 300.0));
        assert_eq!(done.payload.nodes[1].y, 300.0 + NODE_HEIGHT + AUTO_BLOCK_GAP);
        assert_eq!(done.auto_placed, 1);
    }

    #[test]
    fn groups_fit_their_nodes_or_keep_their_rectangle() {
        let done = draft(r##"{"nodes":[{"id":1,"title":"a","x":100,"y":200},{"id":2,"title":"b","x":400,"y":200}],
            "groups":[{"title":"FRAME","nodeIds":[1,2]},{"id":9,"title":"BOX","x":0,"y":0,"w":50,"h":60,"color":"#ABCDEF"}]}"##).finish().unwrap();
        let [fit, boxed] = &done.payload.groups[..] else { panic!("two groups") };
        assert_eq!((fit.x, fit.y), (100.0 - GROUP_PAD_SIDE, 200.0 - GROUP_PAD_TOP));
        assert_eq!(fit.w, 400.0 + NODE_WIDTH + GROUP_PAD_SIDE - fit.x);
        assert_eq!(fit.h, 200.0 + NODE_HEIGHT + GROUP_PAD_BOTTOM - fit.y);
        assert_eq!((fit.id, fit.color.as_str()), (10, DEFAULT_GROUP_COLOR), "new ids continue after the highest given one");
        assert_eq!((boxed.id, boxed.color.as_str()), (9, "#abcdef"));
    }

    #[test]
    fn mistakes_are_refused_with_the_field_that_is_wrong() {
        let refuse = |json: &str| draft(json).finish().unwrap_err();
        assert!(refuse(r#"{"nodes":[{"title":"no id"}]}"#).contains("nodes[0].id"));
        assert!(refuse(r#"{"nodes":[{"id":1,"title":"a"},{"id":1,"title":"b"}]}"#).contains("used twice"));
        assert!(refuse(r#"{"nodes":[{"id":1}]}"#).contains("title is required"));
        assert!(refuse(r#"{"nodes":[{"id":1,"title":"a","x":5}]}"#).contains("both x and y"));
        assert!(refuse(r#"{"nodes":[{"id":1,"title":"a","color":"red"}]}"#).contains("#rrggbb"));
        assert!(refuse(r#"{"nodes":[{"id":1,"title":"a"}],"edges":[{"from":1,"to":7}]}"#).contains("edges[0].to 7"));
        assert!(refuse(r#"{"nodes":[{"id":1,"title":"a"},{"id":2,"title":"b"}],"edges":[{"from":1,"to":2,"route":"zigzag"}]}"#).contains("route"));
        assert!(refuse(r#"{"nodes":[{"id":1,"title":"a"}],"groups":[{"nodeIds":[3]}]}"#).contains("nodeIds: 3"));
        assert!(serde_json::from_str::<FlowDraft>(r#"{"nodes":[{"id":1,"title":"a","subTitle":"typo"}]}"#).is_err(), "unknown fields are refused, not dropped");
    }

    #[test]
    fn finished_payload_round_trips_through_the_stored_json() {
        let done = draft(r#"{"nodes":[{"id":1,"title":"a"}]}"#).finish().unwrap();
        let raw = serde_json::to_string(&done.payload).unwrap();
        assert_eq!(serde_json::from_str::<FlowPayload>(&raw).unwrap(), done.payload);
        assert!(raw.contains(r#""subtitle":"""#) && raw.contains(r#""details":"""#), "every field the view needs is written");
    }
}
