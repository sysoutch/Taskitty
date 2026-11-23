//! Builds the Connections graph of one workspace (see [`taskitty_model::graph`]):
//! live tasks as nodes; `#tk:task` references in descriptions and comments,
//! explicit task links, and hub nodes (tags, milestones, members, boards) as
//! edges. One builder serves the view, the API, the CLI, MCP and the Graphify
//! export, so they always agree.

pub mod graphify;

use std::collections::{HashMap, HashSet};

use crate::sql::Connection;
use taskitty_model::tk_ref::task_refs;
use taskitty_model::{
    day_prefix, ConnectionGraph, EdgeKind, GraphEdge, GraphFilter, GraphNode, MentionRef, NodeKind, TaskLinkKind, TaskMentions, TaskState,
    DEFAULT_MAX_NODES,
};

/// One live card as the builder needs it.
struct CardRow {
    id: i64,
    name: String,
    description: Option<String>,
    board_id: i64,
    state: TaskState,
    added_day: Option<String>,
    due: Option<String>,
}

fn key(kind: NodeKind, id: i64) -> String {
    format!("{}:{id}", kind.key_prefix())
}

fn load_cards(conn: &Connection) -> Result<Vec<CardRow>, rusqlite::Error> {
    let mut st = conn.prepare(
        "SELECT c.id, c.name, c.description, l.board_id, c.done, c.doing, c.onhold, c.added_datetime, c.hasDueDate, c.due_datetime \
         FROM card c JOIN list l ON l.id = c.list_id JOIN board b ON b.id = l.board_id \
         WHERE c.deleted = 0 AND l.deleted = 0 AND b.deleted = 0 ORDER BY c.id",
    )?;
    let rows = st.query_map([], |r| {
        let flag = |i: usize| -> Result<bool, rusqlite::Error> { Ok(r.get::<_, Option<bool>>(i)?.unwrap_or(false)) };
        let state = if flag(4)? {
            TaskState::Done
        } else if flag(6)? {
            TaskState::OnHold
        } else if flag(5)? {
            TaskState::Doing
        } else {
            TaskState::Todo
        };
        let due = if flag(8)? { r.get::<_, Option<String>>(9)? } else { None };
        Ok(CardRow {
            id: r.get(0)?,
            name: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            description: r.get(2)?,
            board_id: r.get(3)?,
            state,
            added_day: r.get::<_, Option<String>>(7)?.map(|d| day_prefix(&d)),
            due,
        })
    })?;
    rows.collect()
}

/// Rows of a two-column `(card_id, other_id)` query.
fn pairs(conn: &Connection, sql: &str) -> Result<Vec<(i64, i64)>, rusqlite::Error> {
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
    rows.collect()
}

/// `id → (label, color)` of a hub table.
fn hub_info(conn: &Connection, sql: &str) -> Result<HashMap<i64, (String, Option<String>)>, rusqlite::Error> {
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map([], |r| {
        Ok((r.get::<_, i64>(0)?, (r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get::<_, Option<String>>(2)?)))
    })?;
    rows.collect()
}

fn in_range(day: &str, filter: &GraphFilter) -> bool {
    filter.from.as_deref().map_or(true, |from| day >= from) && filter.to.as_deref().map_or(true, |to| day <= to)
}

fn matches_filter(card: &CardRow, tags: &HashMap<i64, Vec<i64>>, filter: &GraphFilter) -> bool {
    if !filter.board_ids.is_empty() && !filter.board_ids.contains(&card.board_id) {
        return false;
    }
    if filter.hide_done && card.state == TaskState::Done {
        return false;
    }
    if !filter.tag_ids.is_empty() && !tags.get(&card.id).is_some_and(|t| t.iter().any(|id| filter.tag_ids.contains(id))) {
        return false;
    }
    if filter.from.is_some() || filter.to.is_some() {
        let added = card.added_day.as_deref().is_some_and(|d| in_range(d, filter));
        let due = card.due.as_deref().is_some_and(|d| in_range(&day_prefix(d), filter));
        if !added && !due {
            return false;
        }
    }
    true
}

/// Builds the graph for `filter`. Tasks over the cap are dropped least-connected
/// first (ties: newest first), and hubs are kept only while a kept task uses them.
pub fn build_graph(conn: &Connection, filter: &GraphFilter) -> Result<ConnectionGraph, rusqlite::Error> {
    let cards = load_cards(conn)?;
    let mut card_tags: HashMap<i64, Vec<i64>> = HashMap::new();
    for (card, tag) in pairs(
        conn,
        "SELECT ct.card_id, ct.tag_id FROM card_tag ct JOIN tag t ON t.id = ct.tag_id \
         WHERE COALESCE(ct.deleted, 0) = 0 AND COALESCE(t.deleted, 0) = 0 ORDER BY ct.id",
    )? {
        card_tags.entry(card).or_default().push(tag);
    }
    let mut visible: Vec<&CardRow> = cards.iter().filter(|c| matches_filter(c, &card_tags, filter)).collect();
    let mut in_set: HashSet<i64> = visible.iter().map(|c| c.id).collect();

    let mut edges: Vec<GraphEdge> = Vec::new();
    let mut seen: HashSet<GraphEdge> = HashSet::new();
    let mut push = |edges: &mut Vec<GraphEdge>, from: String, to: String, kind: EdgeKind| {
        let edge = GraphEdge { from, to, kind };
        if seen.insert(edge.clone()) {
            edges.push(edge);
        }
    };

    // Task-to-task: references written in descriptions and comments.
    let mut ref_text: Vec<(i64, String)> = visible.iter().filter_map(|c| c.description.clone().map(|d| (c.id, d))).collect();
    {
        let mut st = conn.prepare("SELECT card_id, message FROM comment ORDER BY id")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)))?;
        for row in rows {
            if let (card, Some(message)) = row? {
                if in_set.contains(&card) {
                    ref_text.push((card, message));
                }
            }
        }
    }
    for (writer, text) in ref_text {
        for target in task_refs(&text) {
            if target != writer && in_set.contains(&target) {
                push(&mut edges, key(NodeKind::Task, writer), key(NodeKind::Task, target), EdgeKind::Ref);
            }
        }
    }
    // Task-to-task: explicit links.
    for (from, to, kind) in crate::links::all_links(conn)? {
        if in_set.contains(&from) && in_set.contains(&to) {
            let kind = match kind {
                TaskLinkKind::Blocks => EdgeKind::Blocks,
                TaskLinkKind::Related => EdgeKind::Related,
                TaskLinkKind::Parent => EdgeKind::Parent,
                TaskLinkKind::FollowUp => EdgeKind::FollowUp,
            };
            push(&mut edges, key(NodeKind::Task, from), key(NodeKind::Task, to), kind);
        }
    }

    // "Only linked tasks": drop tasks without a task-to-task edge (their edges are all hub edges).
    if filter.linked_only {
        let linked: HashSet<String> = edges.iter().flat_map(|e| [e.from.clone(), e.to.clone()]).collect();
        visible.retain(|c| linked.contains(&key(NodeKind::Task, c.id)));
        in_set = visible.iter().map(|c| c.id).collect();
    }

    // Hubs: task → tag / milestone / member / board.
    let mut hubs: HashMap<String, GraphNode> = HashMap::new();
    let hub_node = |kind: NodeKind, id: i64, info: Option<&(String, Option<String>)>, board_id: Option<i64>| GraphNode {
        key: key(kind, id),
        kind,
        ref_id: id,
        label: info.map(|i| i.0.clone()).unwrap_or_default(),
        board_id,
        state: None,
        due: None,
        color: info.and_then(|i| i.1.clone()),
        degree: 0,
    };
    if filter.includes(NodeKind::Tag) {
        let info = hub_info(conn, "SELECT id, name, color FROM tag")?;
        let tag_board: HashMap<i64, i64> = pairs(conn, "SELECT id, board_id FROM tag WHERE board_id IS NOT NULL")?.into_iter().collect();
        for card in &visible {
            for &tag in card_tags.get(&card.id).into_iter().flatten() {
                let node = hub_node(NodeKind::Tag, tag, info.get(&tag), tag_board.get(&tag).copied());
                push(&mut edges, key(NodeKind::Task, card.id), node.key.clone(), EdgeKind::Tag);
                hubs.entry(node.key.clone()).or_insert(node);
            }
        }
    }
    if filter.includes(NodeKind::Milestone) {
        let info = hub_info(
            conn,
            "SELECT m.id, m.name, CASE WHEN COALESCE(mc.hasColor, 0) = 1 THEN mc.color END FROM milestone m \
             LEFT JOIN milestonecategory mc ON mc.id = m.category_id",
        )?;
        for (card, milestone) in pairs(conn, "SELECT card_id, milestone_id FROM card_milestone ORDER BY id")? {
            if in_set.contains(&card) && info.contains_key(&milestone) {
                let node = hub_node(NodeKind::Milestone, milestone, info.get(&milestone), None);
                push(&mut edges, key(NodeKind::Task, card), node.key.clone(), EdgeKind::Milestone);
                hubs.entry(node.key.clone()).or_insert(node);
            }
        }
    }
    if filter.includes(NodeKind::Member) {
        let info = hub_info(conn, "SELECT id, name, NULL FROM member")?;
        for (card, member) in pairs(conn, "SELECT card_id, member_id FROM card_member ORDER BY id")? {
            if in_set.contains(&card) && info.contains_key(&member) {
                let node = hub_node(NodeKind::Member, member, info.get(&member), None);
                push(&mut edges, key(NodeKind::Task, card), node.key.clone(), EdgeKind::Member);
                hubs.entry(node.key.clone()).or_insert(node);
            }
        }
    }
    if filter.includes(NodeKind::Board) {
        let info = hub_info(conn, "SELECT id, name, CASE WHEN COALESCE(hasBackgroundColor, 0) = 1 THEN backgroundColor END FROM board")?;
        for card in &visible {
            let node = hub_node(NodeKind::Board, card.board_id, info.get(&card.board_id), Some(card.board_id));
            push(&mut edges, key(NodeKind::Task, card.id), node.key.clone(), EdgeKind::Board);
            hubs.entry(node.key.clone()).or_insert(node);
        }
    }

    // Cap: keep the most connected tasks.
    let degree_of = |edges: &[GraphEdge]| {
        let mut degree: HashMap<String, u32> = HashMap::new();
        for e in edges {
            *degree.entry(e.from.clone()).or_default() += 1;
            *degree.entry(e.to.clone()).or_default() += 1;
        }
        degree
    };
    let max = filter.max_nodes.unwrap_or(DEFAULT_MAX_NODES) as usize;
    let total_tasks = visible.len();
    let mut kept: Vec<&CardRow> = visible.clone();
    let truncated = kept.len() > max;
    if truncated {
        let degree = degree_of(&edges);
        kept.sort_by_key(|c| (std::cmp::Reverse(degree.get(&key(NodeKind::Task, c.id)).copied().unwrap_or(0)), std::cmp::Reverse(c.id)));
        kept.truncate(max);
        kept.sort_by_key(|c| c.id);
        let kept_keys: HashSet<String> = kept.iter().map(|c| key(NodeKind::Task, c.id)).collect();
        // Every edge starts at a task; task-to-task edges also need their target kept.
        edges.retain(|e| kept_keys.contains(&e.from) && (!e.to.starts_with("task:") || kept_keys.contains(&e.to)));
    }
    let degree = degree_of(&edges);

    let mut nodes: Vec<GraphNode> = kept
        .iter()
        .map(|c| {
            let k = key(NodeKind::Task, c.id);
            GraphNode {
                degree: degree.get(&k).copied().unwrap_or(0),
                key: k,
                kind: NodeKind::Task,
                ref_id: c.id,
                label: c.name.clone(),
                board_id: Some(c.board_id),
                state: Some(c.state),
                due: c.due.clone(),
                color: None,
            }
        })
        .collect();
    let mut hub_nodes: Vec<GraphNode> = hubs
        .into_values()
        .filter_map(|mut n| {
            let d = degree.get(&n.key).copied().unwrap_or(0);
            (d > 0).then(|| {
                n.degree = d;
                n
            })
        })
        .collect();
    hub_nodes.sort_by(|a, b| (a.kind as u8, a.ref_id).cmp(&(b.kind as u8, b.ref_id)));
    nodes.extend(hub_nodes);
    Ok(ConnectionGraph { nodes, edges, truncated, total_tasks: total_tasks as u32 })
}

/// One live card's `(name, done)`; `None` when it is missing, soft-deleted, or
/// its list or board is.
fn live_card(conn: &Connection, id: i64) -> Result<Option<(String, bool)>, rusqlite::Error> {
    let mut st = conn.prepare(
        "SELECT c.name, c.done FROM card c JOIN list l ON l.id = c.list_id JOIN board b ON b.id = l.board_id          WHERE c.id = ? AND c.deleted = 0 AND l.deleted = 0 AND b.deleted = 0",
    )?;
    let mut rows = st.query_map([id], |r| Ok((r.get::<_, Option<String>>(0)?.unwrap_or_default(), r.get::<_, Option<bool>>(1)?.unwrap_or(false))))?;
    rows.next().transpose()
}

/// Which live tasks `card_id` references and which reference it (descriptions
/// and comments), for the task editor's Links card. Runs on every editor open,
/// so it reads only this task's own texts plus rows whose text contains
/// `#tk:task:<id>` (an SQL pre-filter, any letter case); the shared parser
/// then confirms each hit, so `#tk:task:<id>0` or `<id>x` never count.
pub fn task_mentions(conn: &Connection, card_id: i64) -> Result<TaskMentions, rusqlite::Error> {
    let mut out = TaskMentions::default();
    let as_ref = |id: i64, (name, done): (String, bool)| MentionRef { id, name, done };

    // Mentions: references written in this task's description and comments.
    let mut own: Vec<String> = Vec::new();
    {
        let mut st = conn.prepare("SELECT description FROM card WHERE id = ?")?;
        for row in st.query_map([card_id], |r| r.get::<_, Option<String>>(0))? {
            own.extend(row?);
        }
        let mut st = conn.prepare("SELECT message FROM comment WHERE card_id = ? ORDER BY id")?;
        for row in st.query_map([card_id], |r| r.get::<_, Option<String>>(0))? {
            own.extend(row?);
        }
    }
    for text in &own {
        for target in task_refs(text) {
            if target != card_id && !out.mentions.iter().any(|m| m.id == target) {
                if let Some(card) = live_card(conn, target)? {
                    out.mentions.push(as_ref(target, card));
                }
            }
        }
    }

    // Mentioned in: other tasks whose description or comments reference this one.
    let pattern = format!("%#tk:task:{card_id}%");
    let mut writers: Vec<(i64, String)> = Vec::new();
    {
        let mut st = conn.prepare("SELECT id, description FROM card WHERE lower(description) LIKE ? ORDER BY id")?;
        for row in st.query_map(crate::sql::params![pattern.clone()], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)))? {
            if let (id, Some(text)) = row? {
                writers.push((id, text));
            }
        }
        let mut st = conn.prepare("SELECT card_id, message FROM comment WHERE lower(message) LIKE ? ORDER BY id")?;
        for row in st.query_map(crate::sql::params![pattern], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)))? {
            if let (id, Some(text)) = row? {
                writers.push((id, text));
            }
        }
    }
    for (writer, text) in writers {
        if writer != card_id && !out.mentioned_in.iter().any(|m| m.id == writer) && task_refs(&text).contains(&card_id) {
            if let Some(card) = live_card(conn, writer)? {
                out.mentioned_in.push(as_ref(writer, card));
            }
        }
    }
    out.mentioned_in.sort_by_key(|m| m.id);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::AppDb;
    use crate::links::add_task_link;
    use crate::mutate;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use taskitty_model::{EdgeKind, GraphFilter, NodeKind, TaskLinkKind};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn open() -> AppDb {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("taskitty-graph-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        AppDb::open(&dir.join("graph.sqlite")).unwrap()
    }

    struct Seed {
        board: i64,
        list: i64,
        other_board: i64,
        tasks: Vec<i64>,
    }

    /// Board "Main" with one list and `count` tasks, plus an empty board "Other" with a list.
    fn seed(db: &AppDb, count: usize) -> Seed {
        db.with_conn(|c| {
            let board = mutate::create_board(c, "Main", None).unwrap();
            let list = mutate::add_list(c, board, "Todo").unwrap();
            let other_board = mutate::create_board(c, "Other", None).unwrap();
            mutate::add_list(c, other_board, "Todo").unwrap();
            let tasks = (0..count).map(|i| mutate::add_task(c, list, &format!("Task {i}")).unwrap()).collect();
            Seed { board, list, other_board, tasks }
        })
    }

    fn build(db: &AppDb, filter: &GraphFilter) -> taskitty_model::ConnectionGraph {
        db.with_conn(|c| build_graph(c, filter)).unwrap()
    }

    fn task_key(id: i64) -> String {
        format!("task:{id}")
    }

    fn has_edge(g: &taskitty_model::ConnectionGraph, from: &str, to: &str, kind: EdgeKind) -> bool {
        g.edges.iter().any(|e| e.from == from && e.to == to && e.kind == kind)
    }

    fn tasks_only() -> GraphFilter {
        GraphFilter { node_kinds: vec![NodeKind::Task], ..Default::default() }
    }

    #[test]
    fn graph_ref_edges_from_description_and_comments() {
        let db = open();
        let s = seed(&db, 3);
        let (a, b, c) = (s.tasks[0], s.tasks[1], s.tasks[2]);
        db.with_conn(|conn| {
            conn.execute("UPDATE card SET description = ? WHERE id = ?", crate::sql::params![format!("needs #tk:task:{b}"), a]).unwrap();
            mutate::add_comment(conn, c, &format!("see #tk:task:{a}")).unwrap();
        });
        let g = build(&db, &tasks_only());
        assert!(has_edge(&g, &task_key(a), &task_key(b), EdgeKind::Ref));
        assert!(has_edge(&g, &task_key(c), &task_key(a), EdgeKind::Ref));
        assert_eq!(g.edges.len(), 2);
        assert_eq!(g.nodes.len(), 3);
    }

    #[test]
    fn graph_link_edges_have_kinds() {
        let db = open();
        let s = seed(&db, 4);
        let t = &s.tasks;
        db.with_conn(|c| {
            add_task_link(c, t[0], t[1], TaskLinkKind::Blocks).unwrap();
            add_task_link(c, t[0], t[2], TaskLinkKind::Parent).unwrap();
            add_task_link(c, t[3], t[0], TaskLinkKind::FollowUp).unwrap();
            add_task_link(c, t[2], t[1], TaskLinkKind::Related).unwrap();
        });
        let g = build(&db, &tasks_only());
        assert!(has_edge(&g, &task_key(t[0]), &task_key(t[1]), EdgeKind::Blocks));
        assert!(has_edge(&g, &task_key(t[0]), &task_key(t[2]), EdgeKind::Parent));
        assert!(has_edge(&g, &task_key(t[3]), &task_key(t[0]), EdgeKind::FollowUp));
        assert!(has_edge(&g, &task_key(t[1]), &task_key(t[2]), EdgeKind::Related));
        let first = g.nodes.iter().find(|n| n.key == task_key(t[0])).unwrap();
        assert_eq!(first.degree, 3);
    }

    #[test]
    fn graph_hub_nodes_only_when_connected() {
        let db = open();
        let s = seed(&db, 2);
        db.with_conn(|c| {
            let used = mutate::create_tag(c, s.board, "UI", Some("#ff0000")).unwrap();
            mutate::create_tag(c, s.board, "Unused", None).unwrap();
            mutate::add_tag_to_card(c, s.tasks[0], used).unwrap();
            let member = mutate::create_member(c, "Rainer", None).unwrap();
            mutate::add_member_to_card(c, s.tasks[1], member).unwrap();
            let cat = mutate::add_milestone_category(c, "Release").unwrap();
            let ms = mutate::add_milestone(c, cat, "0.9").unwrap();
            mutate::link_card_to_milestone(c, s.tasks[0], ms).unwrap();
        });
        let g = build(&db, &GraphFilter::default());
        let labels: Vec<(NodeKind, &str)> = g.nodes.iter().filter(|n| n.kind != NodeKind::Task).map(|n| (n.kind, n.label.as_str())).collect();
        assert!(labels.contains(&(NodeKind::Tag, "UI")));
        assert!(!labels.iter().any(|(_, l)| *l == "Unused"));
        assert!(labels.contains(&(NodeKind::Member, "Rainer")));
        assert!(labels.contains(&(NodeKind::Milestone, "0.9")));
        assert!(labels.contains(&(NodeKind::Board, "Main")));
        assert!(!labels.iter().any(|(_, l)| *l == "Other"), "a board without visible tasks is not drawn");
        let tag = g.nodes.iter().find(|n| n.label == "UI").unwrap();
        assert_eq!(tag.color.as_deref(), Some("#ff0000"));
        assert!(has_edge(&g, &task_key(s.tasks[0]), &tag.key, EdgeKind::Tag));
        assert!(has_edge(&g, &task_key(s.tasks[0]), &format!("board:{}", s.board), EdgeKind::Board));
    }

    #[test]
    fn graph_filters_board_tag_date_done() {
        let db = open();
        let s = seed(&db, 3);
        let other_task = db.with_conn(|c| {
            let list: i64 = c.query_row("SELECT id FROM list WHERE board_id = ?", [s.other_board], |r| r.get(0)).unwrap();
            mutate::add_task(c, list, "Elsewhere").unwrap()
        });
        let tag = db.with_conn(|c| {
            let tag = mutate::create_tag(c, s.board, "Bug", None).unwrap();
            mutate::add_tag_to_card(c, s.tasks[1], tag).unwrap();
            c.execute("UPDATE card SET done = 1 WHERE id = ?", [s.tasks[2]]).unwrap();
            c.execute("UPDATE card SET added_datetime = '2026-01-01T10:00:00.000Z' WHERE id = ?", [s.tasks[0]]).unwrap();
            c.execute("UPDATE card SET added_datetime = '2026-03-01T10:00:00.000Z', hasDueDate = 1, due_datetime = '2026-02-10T10:00:00.000Z' WHERE id = ?", [s.tasks[1]]).unwrap();
            tag
        });
        let ids = |g: &taskitty_model::ConnectionGraph| -> Vec<i64> {
            let mut v: Vec<i64> = g.nodes.iter().filter(|n| n.kind == NodeKind::Task).map(|n| n.ref_id).collect();
            v.sort();
            v
        };
        let board_only = GraphFilter { board_ids: vec![s.other_board], ..tasks_only() };
        assert_eq!(ids(&build(&db, &board_only)), vec![other_task]);
        let by_tag = GraphFilter { tag_ids: vec![tag], ..tasks_only() };
        assert_eq!(ids(&build(&db, &by_tag)), vec![s.tasks[1]]);
        let no_done = GraphFilter { hide_done: true, board_ids: vec![s.board], ..tasks_only() };
        assert_eq!(ids(&build(&db, &no_done)), vec![s.tasks[0], s.tasks[1]]);
        let feb = GraphFilter { from: Some("2026-02-01".into()), to: Some("2026-02-28".into()), ..tasks_only() };
        assert_eq!(ids(&build(&db, &feb)), vec![s.tasks[1]], "due date inside the range counts");
        let jan = GraphFilter { from: Some("2026-01-01".into()), to: Some("2026-01-01".into()), ..tasks_only() };
        assert_eq!(ids(&build(&db, &jan)), vec![s.tasks[0]], "range is inclusive");
        let _ = s.list;
    }

    #[test]
    fn graph_drops_dangling_and_self_refs() {
        let db = open();
        let s = seed(&db, 2);
        let (a, b) = (s.tasks[0], s.tasks[1]);
        db.with_conn(|c| {
            c.execute(
                "UPDATE card SET description = ? WHERE id = ?",
                crate::sql::params![format!("#tk:task:{a} #tk:task:99999 #tk:task:{b}"), a],
            )
            .unwrap();
            c.execute("UPDATE card SET deleted = 1 WHERE id = ?", [b]).unwrap();
        });
        let g = build(&db, &tasks_only());
        assert!(g.edges.is_empty(), "{:?}", g.edges);
        assert_eq!(g.nodes.len(), 1);
    }

    #[test]
    fn graph_dedupes_edges() {
        let db = open();
        let s = seed(&db, 2);
        let (a, b) = (s.tasks[0], s.tasks[1]);
        db.with_conn(|c| {
            c.execute("UPDATE card SET description = ? WHERE id = ?", crate::sql::params![format!("#tk:task:{b} and #tk:task:{b}"), a]).unwrap();
            mutate::add_comment(c, a, &format!("again #tk:task:{b}")).unwrap();
        });
        let g = build(&db, &tasks_only());
        assert_eq!(g.edges.len(), 1);
    }

    #[test]
    fn graph_caps_to_most_connected() {
        let db = open();
        let s = seed(&db, 450);
        let hub = s.tasks[0];
        // Tasks 1..=10 reference the hub, so hub (degree 10) and them (degree 1) must survive a cap.
        db.with_conn(|c| {
            for &t in &s.tasks[1..=10] {
                c.execute("UPDATE card SET description = ? WHERE id = ?", crate::sql::params![format!("#tk:task:{hub}"), t]).unwrap();
            }
        });
        let g = build(&db, &GraphFilter { max_nodes: Some(400), ..tasks_only() });
        let task_nodes: Vec<_> = g.nodes.iter().filter(|n| n.kind == NodeKind::Task).collect();
        assert_eq!(task_nodes.len(), 400);
        assert!(g.truncated);
        assert_eq!(g.total_tasks, 450);
        for &t in &s.tasks[0..=10] {
            assert!(task_nodes.iter().any(|n| n.ref_id == t), "connected task {t} kept");
        }
        assert_eq!(g.edges.len(), 10);
        let untruncated = build(&db, &GraphFilter { max_nodes: Some(1000), ..tasks_only() });
        assert!(!untruncated.truncated);
    }

    #[test]
    fn graph_node_kind_toggle() {
        let db = open();
        let s = seed(&db, 1);
        db.with_conn(|c| {
            let member = mutate::create_member(c, "Rainer", None).unwrap();
            mutate::add_member_to_card(c, s.tasks[0], member).unwrap();
        });
        let g = build(&db, &GraphFilter { node_kinds: vec![NodeKind::Task, NodeKind::Board], ..Default::default() });
        assert!(!g.nodes.iter().any(|n| n.kind == NodeKind::Member));
        assert!(g.nodes.iter().any(|n| n.kind == NodeKind::Board));
        assert!(!g.edges.iter().any(|e| e.kind == EdgeKind::Member));
    }

    #[test]
    fn graph_task_state_and_label() {
        let db = open();
        let s = seed(&db, 2);
        db.with_conn(|c| c.execute("UPDATE card SET doing = 1 WHERE id = ?", [s.tasks[1]])).unwrap();
        let g = build(&db, &tasks_only());
        let n = g.nodes.iter().find(|n| n.ref_id == s.tasks[1]).unwrap();
        assert_eq!(n.state, Some(taskitty_model::TaskState::Doing));
        assert_eq!(n.label, "Task 1");
        assert_eq!(n.board_id, Some(s.board));
    }

    #[test]
    fn task_mentions_both_directions() {
        let db = open();
        let s = seed(&db, 3);
        let (a, b, c) = (s.tasks[0], s.tasks[1], s.tasks[2]);
        db.with_conn(|conn| {
            conn.execute("UPDATE card SET description = ? WHERE id = ?", crate::sql::params![format!("#tk:task:{b} #tk:task:{a} #tk:task:777"), a]).unwrap();
            mutate::add_comment(conn, c, &format!("blocked by #tk:task:{a}")).unwrap();
        });
        let m = db.with_conn(|conn| task_mentions(conn, a)).unwrap();
        assert_eq!(m.mentions.iter().map(|r| (r.id, r.name.as_str())).collect::<Vec<_>>(), vec![(b, "Task 1")]);
        assert_eq!(m.mentioned_in.iter().map(|r| r.id).collect::<Vec<_>>(), vec![c]);
    }

    #[test]
    fn graph_linked_only_keeps_tasks_with_task_edges() {
        let db = open();
        let s = seed(&db, 4);
        let t = &s.tasks;
        db.with_conn(|c| {
            add_task_link(c, t[0], t[1], TaskLinkKind::Blocks).unwrap();
            c.execute("UPDATE card SET description = ? WHERE id = ?", crate::sql::params![format!("#tk:task:{}", t[0]), t[2]]).unwrap();
        });
        let g = build(&db, &GraphFilter { linked_only: true, ..Default::default() });
        let mut ids: Vec<i64> = g.nodes.iter().filter(|n| n.kind == NodeKind::Task).map(|n| n.ref_id).collect();
        ids.sort();
        assert_eq!(ids, vec![t[0], t[1], t[2]], "the unlinked task is left out");
        assert!(g.nodes.iter().any(|n| n.kind == NodeKind::Board), "hubs of kept tasks stay");
        assert_eq!(g.total_tasks, 3);
    }

    /// Pins what the SQL pre-filter in `task_mentions` must keep: any letter
    /// case, comments as well as descriptions, and no prefix matches.
    #[test]
    fn task_mentions_case_insensitive_and_exact_ids() {
        let db = open();
        let s = seed(&db, 4);
        let (a, b, c, d) = (s.tasks[0], s.tasks[1], s.tasks[2], s.tasks[3]);
        db.with_conn(|conn| {
            mutate::add_comment(conn, b, &format!("see #TK:Task:{a}")).unwrap();
            conn.execute("UPDATE card SET description = ? WHERE id = ?", crate::sql::params![format!("#tk:task:{a}0 and #tk:task:{a}x"), c]).unwrap();
            mutate::add_comment(conn, a, &format!("depends on #tk:TASK:{d}")).unwrap();
        });
        let m = db.with_conn(|conn| task_mentions(conn, a)).unwrap();
        assert_eq!(m.mentioned_in.iter().map(|r| r.id).collect::<Vec<_>>(), vec![b]);
        assert_eq!(m.mentions.iter().map(|r| r.id).collect::<Vec<_>>(), vec![d]);
    }
}
