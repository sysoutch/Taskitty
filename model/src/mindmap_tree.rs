//! Pure mind map structure helpers: parent/child relations, branch colours,
//! collapsed-branch visibility, the tidy left/right tree layout and the
//! Markdown outline export. No DOM or signals, so it is unit-tested natively.
//! Shared by the Mind map view (frontend) and the automation API, which lays
//! out thoughts that agents add without a position the same way the view's
//! Tidy button would.

use std::collections::{HashMap, HashSet};

use crate::MindMapThought;

/// Branch colours for the root's direct children (cycled), readable on light
/// and dark themes.
pub const BRANCH_COLORS: [&str; 8] = [
    "#f97316", "#8b5cf6", "#06b6d4", "#22c55e", "#ec4899", "#eab308", "#3b82f6", "#ef4444",
];

/// Horizontal distance between a node and its children in the tidy layout.
pub const LEVEL_GAP: f64 = 230.0;
/// Vertical distance between neighbouring leaves in the tidy layout.
pub const ROW_GAP: f64 = 58.0;

/// The parent of `id`, ignoring dangling parent ids (a deleted parent makes
/// the thought a top-level topic).
pub fn parent_of(items: &[MindMapThought], id: i64) -> Option<i64> {
    let parent = items.iter().find(|t| t.id == id)?.parent_id?;
    items.iter().any(|t| t.id == parent).then_some(parent)
}

/// Direct children of `id` (or the top-level topics for `None`), ordered top
/// to bottom so siblings follow their on-canvas order.
pub fn children_of(items: &[MindMapThought], id: Option<i64>) -> Vec<i64> {
    let mut kids: Vec<&MindMapThought> = items.iter().filter(|t| parent_of(items, t.id) == id).collect();
    kids.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.id.cmp(&b.id)));
    kids.into_iter().map(|t| t.id).collect()
}

/// Ancestors of `id`, nearest first. Stops on a cycle.
pub fn ancestors(items: &[MindMapThought], id: i64) -> Vec<i64> {
    let mut out = Vec::new();
    let mut current = parent_of(items, id);
    while let Some(p) = current {
        if p == id || out.contains(&p) {
            break;
        }
        out.push(p);
        current = parent_of(items, p);
    }
    out
}

/// `id` and everything below it.
pub fn subtree(items: &[MindMapThought], id: i64) -> Vec<i64> {
    let mut out = vec![id];
    let mut i = 0;
    while i < out.len() {
        for child in children_of(items, Some(out[i])) {
            if !out.contains(&child) {
                out.push(child);
            }
        }
        i += 1;
    }
    out
}

/// The topmost ancestor (the node itself for a top-level topic).
pub fn root_of(items: &[MindMapThought], id: i64) -> i64 {
    ancestors(items, id).last().copied().unwrap_or(id)
}

pub fn depth_of(items: &[MindMapThought], id: i64) -> usize {
    ancestors(items, id).len()
}

/// Branch colour: roots use the theme accent (`None`); everything else takes
/// the colour of its first-level branch.
pub fn branch_color(items: &[MindMapThought], id: i64) -> Option<&'static str> {
    let chain = ancestors(items, id);
    let branch = match chain.len() {
        0 => return None,
        1 => id,
        n => chain[n - 2],
    };
    let root = chain[chain.len() - 1];
    // Creation (id) order, not on-canvas order, so colours survive re-layouts.
    let mut branches = children_of(items, Some(root));
    branches.sort_unstable();
    let index = branches.iter().position(|c| *c == branch).unwrap_or(0);
    Some(BRANCH_COLORS[index % BRANCH_COLORS.len()])
}

/// Thoughts that are shown: everything without a collapsed ancestor.
pub fn visible_ids(items: &[MindMapThought], collapsed: &HashSet<i64>) -> HashSet<i64> {
    items
        .iter()
        .filter(|t| !ancestors(items, t.id).iter().any(|a| collapsed.contains(a)))
        .map(|t| t.id)
        .collect()
}

/// Which side of its root a node sits on: true for the right-hand side.
pub fn on_right_side(items: &[MindMapThought], id: i64) -> bool {
    let root = root_of(items, id);
    let x = |n: i64| items.iter().find(|t| t.id == n).map(|t| t.x).unwrap_or(0.0);
    root == id || x(id) >= x(root)
}

/// Tidy layout: each root keeps its position; its children alternate between
/// the right and left side (balanced by leaf count) and every subtree is laid
/// out as a horizontal tree with leaves `ROW_GAP` apart. Returns new centres.
pub fn tidy_layout(items: &[MindMapThought]) -> HashMap<i64, (f64, f64)> {
    let mut out = HashMap::new();
    let leaves = |id: i64| -> usize {
        subtree(items, id).iter().filter(|n| children_of(items, Some(**n)).is_empty()).count().max(1)
    };
    for root in children_of(items, None) {
        let Some(r) = items.iter().find(|t| t.id == root) else { continue };
        let (rx, ry) = (r.x, r.y);
        out.insert(root, (rx, ry));
        let mut right = Vec::new();
        let mut left = Vec::new();
        let (mut right_leaves, mut left_leaves) = (0, 0);
        for child in children_of(items, Some(root)) {
            let n = leaves(child);
            if right_leaves <= left_leaves {
                right.push(child);
                right_leaves += n;
            } else {
                left.push(child);
                left_leaves += n;
            }
        }
        for (side, kids, total) in [(1.0, right, right_leaves), (-1.0, left, left_leaves)] {
            let mut cursor = ry - (total.saturating_sub(1)) as f64 * ROW_GAP / 2.0;
            for child in kids {
                place(items, child, rx + side * LEVEL_GAP, side, &mut cursor, &mut out);
            }
        }
    }
    out
}

/// Places `id` at column `x`, centred on its leaves, advancing `cursor` (the
/// next free leaf row) as leaves are assigned. `side` is 1.0 for a branch
/// growing right of its root and -1.0 for one growing left. Public so callers
/// can lay out a single new branch beside existing ones (`cursor` = its first
/// free row) without moving anything else.
pub fn place(items: &[MindMapThought], id: i64, x: f64, side: f64, cursor: &mut f64, out: &mut HashMap<i64, (f64, f64)>) -> f64 {
    let kids = children_of(items, Some(id));
    let y = if kids.is_empty() {
        let y = *cursor;
        *cursor += ROW_GAP;
        y
    } else {
        let ys: Vec<f64> = kids.iter().map(|k| place(items, *k, x + side * LEVEL_GAP, side, cursor, out)).collect();
        (ys[0] + ys[ys.len() - 1]) / 2.0
    };
    out.insert(id, (x, y));
    y
}

/// Markdown outline of the whole map: each top-level topic is a heading, its
/// branches nested bullets; notes follow as indented quote lines.
pub fn outline_markdown(items: &[MindMapThought]) -> String {
    fn walk(items: &[MindMapThought], id: i64, depth: usize, out: &mut String) {
        let Some(t) = items.iter().find(|t| t.id == id) else { return };
        let indent = "  ".repeat(depth);
        out.push_str(&format!("{indent}- {}\n", t.title.trim()));
        if let Some(body) = t.body.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
            for line in body.lines() {
                out.push_str(&format!("{indent}  > {line}\n"));
            }
        }
        for child in children_of(items, Some(id)) {
            walk(items, child, depth + 1, out);
        }
    }
    let mut out = String::new();
    for root in children_of(items, None) {
        let Some(t) = items.iter().find(|t| t.id == root) else { continue };
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("# {}\n\n", t.title.trim()));
        if let Some(body) = t.body.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
            out.push_str(&format!("{body}\n\n"));
        }
        for child in children_of(items, Some(root)) {
            walk(items, child, 0, &mut out);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: i64, parent: Option<i64>, x: f64, y: f64) -> MindMapThought {
        MindMapThought { id, title: format!("n{id}"), body: None, parent_id: parent, x, y }
    }

    fn sample() -> Vec<MindMapThought> {
        vec![t(1, None, 500.0, 300.0), t(2, Some(1), 700.0, 200.0), t(3, Some(1), 300.0, 300.0), t(4, Some(2), 900.0, 180.0), t(5, Some(2), 900.0, 240.0)]
    }

    #[test]
    fn relations_follow_parent_ids_and_ignore_dangling_parents() {
        let mut items = sample();
        items.push(t(6, Some(99), 0.0, 0.0));
        assert_eq!(children_of(&items, Some(1)), vec![2, 3]);
        assert_eq!(children_of(&items, None), vec![6, 1], "dangling parent makes a top-level topic");
        assert_eq!(ancestors(&items, 4), vec![2, 1]);
        assert_eq!(subtree(&items, 2), vec![2, 4, 5]);
        assert_eq!(root_of(&items, 5), 1);
        assert_eq!(depth_of(&items, 5), 2);
    }

    #[test]
    fn branch_colours_follow_first_level_branch() {
        let mut items = sample();
        // Moving branch 3 above branch 2 on the canvas must not swap colours.
        items[2].y = 0.0;
        assert_eq!(branch_color(&items, 1), None);
        assert_eq!(branch_color(&items, 2), Some(BRANCH_COLORS[0]));
        assert_eq!(branch_color(&items, 5), Some(BRANCH_COLORS[0]));
        assert_eq!(branch_color(&items, 3), Some(BRANCH_COLORS[1]));
    }

    #[test]
    fn collapsing_hides_descendants_only() {
        let items = sample();
        let visible = visible_ids(&items, &HashSet::from([2]));
        assert!(visible.contains(&2) && visible.contains(&3));
        assert!(!visible.contains(&4) && !visible.contains(&5));
    }

    #[test]
    fn cycles_do_not_loop_forever() {
        let items = vec![t(1, Some(2), 0.0, 0.0), t(2, Some(1), 0.0, 0.0)];
        assert_eq!(ancestors(&items, 1), vec![2]);
    }

    #[test]
    fn tidy_layout_balances_sides_and_spaces_leaves() {
        let items = sample();
        let pos = tidy_layout(&items);
        assert_eq!(pos[&1], (500.0, 300.0), "root keeps its position");
        assert_eq!(pos[&2].0, 500.0 + LEVEL_GAP, "first branch goes right");
        assert_eq!(pos[&3].0, 500.0 - LEVEL_GAP, "second branch balances left");
        assert_eq!(pos[&4].0, 500.0 + 2.0 * LEVEL_GAP);
        assert_eq!(pos[&5].1 - pos[&4].1, ROW_GAP);
        assert_eq!(pos[&2].1, (pos[&4].1 + pos[&5].1) / 2.0, "parent centred on its children");
    }

    #[test]
    fn outline_nests_branches_under_topic_heading() {
        let mut items = sample();
        items[1].body = Some("why".into());
        let md = outline_markdown(&items);
        assert!(md.starts_with("# n1\n\n- n2\n  > why\n  - n4\n  - n5\n- n3\n"), "{md}");
    }
}
