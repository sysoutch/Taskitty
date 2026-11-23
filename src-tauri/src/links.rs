//! Task links (`card_link` table): storage plus the integrity rules every entry
//! point shares (desktop IPC, browser server, local API, CLI and MCP all call
//! these functions, so an agent cannot store a link the editor would refuse).

use std::collections::{HashMap, HashSet, VecDeque};

use crate::db::now_utc;
use crate::sql::{params, Connection};
pub use taskitty_model::{TaskLink, TaskLinkKind};

/// Ids of live cards (see [`LIVE_CARD`]), for `IN (...)` filters.
const LIVE_IDS: &str = "SELECT c.id FROM card c JOIN list l ON l.id = c.list_id JOIN board b ON b.id = l.board_id \
     WHERE c.deleted = 0 AND l.deleted = 0 AND b.deleted = 0";

/// The card is live: not soft-deleted, and neither is its list or board.
const LIVE_CARD: &str = "SELECT c.id FROM card c JOIN list l ON l.id = c.list_id JOIN board b ON b.id = l.board_id \
     WHERE c.id = ? AND c.deleted = 0 AND l.deleted = 0 AND b.deleted = 0";

fn card_is_live(conn: &Connection, card_id: i64) -> Result<bool, String> {
    let mut st = conn.prepare(LIVE_CARD).map_err(|e| e.to_string())?;
    let found = st.query_map(params![card_id], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())?.next().is_some();
    Ok(found)
}

/// Every link between live cards, as `(from, to, kind)`. Rows with an unknown
/// kind (written by a newer app) are skipped rather than failing the graph.
pub fn all_links(conn: &Connection) -> Result<Vec<(i64, i64, TaskLinkKind)>, rusqlite::Error> {
    let mut st = conn.prepare(&format!(
        "SELECT k.from_card_id, k.to_card_id, k.kind FROM card_link k \
         WHERE k.from_card_id IN ({LIVE_IDS}) AND k.to_card_id IN ({LIVE_IDS}) ORDER BY k.id"
    ))?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (from, to, kind) = row?;
        if let Some(kind) = TaskLinkKind::parse(&kind) {
            out.push((from, to, kind));
        }
    }
    Ok(out)
}

/// The links of one task, seen from that task (see [`TaskLink`]).
pub fn list_task_links(conn: &Connection, card_id: i64) -> Result<Vec<TaskLink>, String> {
    let mut st = conn
        .prepare(
            "SELECT k.id, k.from_card_id, k.to_card_id, k.kind, k.added_datetime, o.id, o.name, o.done, \
                    CASE WHEN o.deleted = 0 AND COALESCE(l.deleted, 0) = 0 AND COALESCE(b.deleted, 0) = 0 THEN 0 ELSE 1 END \
             FROM card_link k JOIN card o ON o.id = CASE WHEN k.from_card_id = ? THEN k.to_card_id ELSE k.from_card_id END \
             LEFT JOIN list l ON l.id = o.list_id LEFT JOIN board b ON b.id = l.board_id \
             JOIN card s ON s.id = ? \
             WHERE (k.from_card_id = ? OR k.to_card_id = ?) AND s.deleted = 0 ORDER BY k.id",
        )
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map(params![card_id, card_id, card_id, card_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<bool>>(7)?,
                r.get::<_, i64>(8)? != 0,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let (id, from, to, kind, added, other_id, other_name, other_done, other_trashed) = row.map_err(|e| e.to_string())?;
        let Some(kind) = TaskLinkKind::parse(&kind) else { continue };
        out.push(TaskLink {
            id,
            from_card_id: from,
            to_card_id: to,
            kind,
            added_datetime: added,
            other_id,
            other_name: other_name.unwrap_or_default(),
            other_done: other_done.unwrap_or(false),
            other_trashed,
            outgoing: from == card_id,
        });
    }
    Ok(out)
}

/// Whether `start` reaches `goal` following `kind` links forward (from → to).
fn reaches(conn: &Connection, start: i64, goal: i64, kind: TaskLinkKind) -> Result<bool, String> {
    let mut st = conn.prepare("SELECT to_card_id FROM card_link WHERE from_card_id = ? AND kind = ?").map_err(|e| e.to_string())?;
    let mut seen = HashSet::from([start]);
    let mut queue = VecDeque::from([start]);
    while let Some(node) = queue.pop_front() {
        if node == goal {
            return Ok(true);
        }
        let next = st
            .query_map(params![node, kind.as_str()], |r| r.get::<_, i64>(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        for n in next {
            if seen.insert(n) {
                queue.push_back(n);
            }
        }
    }
    Ok(false)
}

/// The "one parent" refusal; says so when the parent sits in the trash (its
/// link then only shows, removable, in the Links card).
fn parent_taken(conn: &Connection, child: i64, parent: i64) -> Result<String, String> {
    Ok(if card_is_live(conn, parent)? {
        format!("task #{child} already has a parent (#{parent})")
    } else {
        format!("task #{child} already has a parent (#{parent}, in the trash)")
    })
}

/// Adds a link after checking every rule; returns the new link id. Errors are
/// plain sentences meant to be shown to the user or returned to an agent.
pub fn add_task_link(conn: &Connection, from: i64, to: i64, kind: TaskLinkKind) -> Result<i64, String> {
    if from == to {
        return Err("a task cannot link to itself".into());
    }
    for id in [from, to] {
        if !card_is_live(conn, id)? {
            return Err(format!("task #{id} does not exist"));
        }
    }
    // `related` has no direction: one row per pair, smaller id first.
    let (from, to) = if kind == TaskLinkKind::Related { (from.min(to), from.max(to)) } else { (from, to) };
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM card_link WHERE from_card_id = ? AND to_card_id = ? AND kind = ?",
            params![from, to, kind.as_str()],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if exists > 0 {
        return Err("that link already exists".into());
    }
    if kind == TaskLinkKind::Parent {
        let mut st = conn
            .prepare("SELECT from_card_id FROM card_link WHERE to_card_id = ? AND kind = 'parent'")
            .map_err(|e| e.to_string())?;
        let parent = st.query_map(params![to], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())?.next();
        if let Some(parent) = parent {
            let parent = parent.map_err(|e| e.to_string())?;
            return Err(parent_taken(conn, to, parent)?);
        }
    }
    if matches!(kind, TaskLinkKind::Parent | TaskLinkKind::Blocks) && reaches(conn, to, from, kind)? {
        return Err("that link would create a loop".into());
    }
    let inserted = conn.execute(
        "INSERT INTO card_link (from_card_id, to_card_id, kind, added_datetime) VALUES (?, ?, ?, ?)",
        params![from, to, kind.as_str(), now_utc()],
    );
    if let Err(error) = inserted {
        // Another writer got there first (unique constraints): report it like the checks above.
        if kind == TaskLinkKind::Parent {
            if let Ok(parent) = conn.query_row(
                "SELECT from_card_id FROM card_link WHERE to_card_id = ? AND kind = 'parent'",
                params![to],
                |r| r.get::<_, i64>(0),
            ) {
                if parent != from {
                    return Err(parent_taken(conn, to, parent)?);
                }
            }
        }
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM card_link WHERE from_card_id = ? AND to_card_id = ? AND kind = ?",
                params![from, to, kind.as_str()],
                |r| r.get(0),
            )
            .unwrap_or(0);
        return Err(if exists > 0 { "that link already exists".into() } else { error.to_string() });
    }
    Ok(conn.last_insert_rowid())
}

pub fn remove_task_link(conn: &Connection, link_id: i64) -> Result<(), String> {
    let removed = conn.execute("DELETE FROM card_link WHERE id = ?", params![link_id]).map_err(|e| e.to_string())?;
    if removed == 0 {
        return Err(format!("link {link_id} does not exist"));
    }
    Ok(())
}

/// Makes the database itself enforce "one parent per task": the rule check in
/// [`add_task_link`] and the insert are separate statements, and the desktop
/// app and the local API may write the same workspace at once. Extra parent
/// rows from before the index (keeping the oldest) are removed first so opening
/// a workspace never fails on it. Same SQL on SQLite and PostgreSQL.
pub fn ensure_link_indexes(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute(
        "DELETE FROM card_link WHERE kind = 'parent' AND id NOT IN          (SELECT MIN(id) FROM card_link WHERE kind = 'parent' GROUP BY to_card_id)",
        [],
    )?;
    conn.execute("CREATE UNIQUE INDEX IF NOT EXISTS card_link_one_parent ON card_link (to_card_id) WHERE kind = 'parent'", [])?;
    Ok(())
}

/// Deletes links whose cards no longer exist. Cascades handle normal deletes;
/// this catches snapshots edited without foreign keys (e.g. by taskitty-server).
///
/// Known limit: `card.id` is a plain `INTEGER PRIMARY KEY` (Unity-compatible
/// schema, no AUTOINCREMENT), so SQLite may hand a deleted card's id to the
/// next new card. If something deletes a card without the cascade *and*
/// creates another one before this cleanup runs, the orphan link would attach
/// to the new card. Desktop, API and browser deletes all cascade, so only
/// external snapshot editors can trigger it; they should delete `card_link`
/// rows together with the card.
pub fn remove_orphan_links(conn: &Connection) -> Result<usize, rusqlite::Error> {
    conn.execute(
        "DELETE FROM card_link WHERE from_card_id NOT IN (SELECT id FROM card) OR to_card_id NOT IN (SELECT id FROM card)",
        [],
    )
}

/// Copies the links among a copied set of cards (`map`: source id → new id) into
/// `dst`. Returns how many links touching the set were dropped because their
/// other end stayed behind.
pub fn copy_links_within(src: &Connection, dst: &Connection, map: &HashMap<i64, i64>) -> Result<usize, rusqlite::Error> {
    let mut dropped = 0;
    for (from, to, kind) in all_links(src)? {
        match (map.get(&from), map.get(&to)) {
            (Some(&new_from), Some(&new_to)) => {
                let (a, b) = if kind == TaskLinkKind::Related { (new_from.min(new_to), new_from.max(new_to)) } else { (new_from, new_to) };
                dst.execute(
                    "INSERT INTO card_link (from_card_id, to_card_id, kind, added_datetime) VALUES (?, ?, ?, ?)",
                    params![a, b, kind.as_str(), now_utc()],
                )?;
            }
            (Some(_), None) | (None, Some(_)) => dropped += 1,
            (None, None) => {}
        }
    }
    Ok(dropped)
}

/// How many links connect `card_ids` to cards outside that set (they are lost
/// when the set moves to another workspace).
pub fn links_leaving(conn: &Connection, card_ids: &[i64]) -> Result<usize, rusqlite::Error> {
    let set: HashSet<i64> = card_ids.iter().copied().collect();
    Ok(all_links(conn)?.into_iter().filter(|(a, b, _)| set.contains(a) != set.contains(b)).count())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::AppDb;
    use crate::mutate;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_path() -> std::path::PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("taskitty-links-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("links.sqlite")
    }

    /// A workspace with one board, one list and `count` cards; returns the db and card ids.
    fn seeded(count: usize) -> (AppDb, Vec<i64>) {
        let db = AppDb::open(&temp_path()).unwrap();
        let ids = db.with_conn(|c| {
            let board = mutate::create_board(c, "B", None).unwrap();
            let list = mutate::add_list(c, board, "L").unwrap();
            (0..count).map(|i| mutate::add_task(c, list, &format!("Task {i}")).unwrap()).collect::<Vec<_>>()
        });
        (db, ids)
    }

    #[test]
    fn link_rules_refuse_self() {
        let (db, t) = seeded(1);
        let err = db.with_conn(|c| add_task_link(c, t[0], t[0], TaskLinkKind::Blocks)).unwrap_err();
        assert_eq!(err, "a task cannot link to itself");
    }

    #[test]
    fn link_rules_refuse_missing_card() {
        let (db, t) = seeded(1);
        let err = db.with_conn(|c| add_task_link(c, t[0], 9999, TaskLinkKind::Related)).unwrap_err();
        assert_eq!(err, "task #9999 does not exist");
    }

    #[test]
    fn link_rules_single_parent() {
        let (db, t) = seeded(3);
        db.with_conn(|c| add_task_link(c, t[0], t[2], TaskLinkKind::Parent)).unwrap();
        let err = db.with_conn(|c| add_task_link(c, t[1], t[2], TaskLinkKind::Parent)).unwrap_err();
        assert_eq!(err, format!("task #{} already has a parent (#{})", t[2], t[0]));
    }

    /// Two writers (desktop + an agent through the API) can both pass the
    /// "already has a parent" check; the database must still refuse the second row.
    #[test]
    fn database_refuses_a_second_parent_even_without_the_check() {
        let (db, t) = seeded(3);
        db.with_conn(|c| add_task_link(c, t[0], t[2], TaskLinkKind::Parent)).unwrap();
        let raced = db.with_conn(|c| c.execute("INSERT INTO card_link (from_card_id, to_card_id, kind) VALUES (?, ?, 'parent')", crate::sql::params![t[1], t[2]]));
        assert!(raced.is_err(), "unique parent index must reject the row");
        let parents: i64 = db.with_conn(|c| c.query_row("SELECT COUNT(*) FROM card_link WHERE kind = 'parent' AND to_card_id = ?", [t[2]], |r| r.get(0))).unwrap();
        assert_eq!(parents, 1);
    }

    #[test]
    fn link_rules_parent_cycle() {
        let (db, t) = seeded(3);
        db.with_conn(|c| add_task_link(c, t[0], t[1], TaskLinkKind::Parent)).unwrap();
        db.with_conn(|c| add_task_link(c, t[1], t[2], TaskLinkKind::Parent)).unwrap();
        let err = db.with_conn(|c| add_task_link(c, t[2], t[0], TaskLinkKind::Parent)).unwrap_err();
        assert_eq!(err, "that link would create a loop");
    }

    #[test]
    fn link_rules_blocks_cycle() {
        let (db, t) = seeded(2);
        db.with_conn(|c| add_task_link(c, t[0], t[1], TaskLinkKind::Blocks)).unwrap();
        let err = db.with_conn(|c| add_task_link(c, t[1], t[0], TaskLinkKind::Blocks)).unwrap_err();
        assert_eq!(err, "that link would create a loop");
    }

    #[test]
    fn link_rules_related_is_symmetric() {
        let (db, t) = seeded(2);
        db.with_conn(|c| add_task_link(c, t[1], t[0], TaskLinkKind::Related)).unwrap();
        let err = db.with_conn(|c| add_task_link(c, t[0], t[1], TaskLinkKind::Related)).unwrap_err();
        assert_eq!(err, "that link already exists");
        let (from, to): (i64, i64) = db
            .with_conn(|c| c.query_row("SELECT from_card_id, to_card_id FROM card_link", [], |r| Ok((r.get(0)?, r.get(1)?))))
            .unwrap();
        assert_eq!((from, to), (t[0].min(t[1]), t[0].max(t[1])));
    }

    #[test]
    fn link_rules_duplicate() {
        let (db, t) = seeded(2);
        db.with_conn(|c| add_task_link(c, t[0], t[1], TaskLinkKind::Blocks)).unwrap();
        let err = db.with_conn(|c| add_task_link(c, t[0], t[1], TaskLinkKind::Blocks)).unwrap_err();
        assert_eq!(err, "that link already exists");
    }

    #[test]
    fn links_cascade_on_card_delete() {
        let (db, t) = seeded(2);
        db.with_conn(|c| add_task_link(c, t[0], t[1], TaskLinkKind::Blocks)).unwrap();
        db.with_conn(|c| mutate::delete_task(c, t[1])).unwrap();
        assert!(db.with_conn(|c| list_task_links(c, t[0])).unwrap().is_empty());
        let rows: i64 = db.with_conn(|c| c.query_row("SELECT COUNT(*) FROM card_link", [], |r| r.get(0))).unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn orphan_links_removed_on_open() {
        let path = temp_path();
        let db = AppDb::open(&path).unwrap();
        db.with_conn(|c| {
            c.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
            c.execute("INSERT INTO card_link (from_card_id, to_card_id, kind) VALUES (500, 501, 'blocks')", []).unwrap();
        });
        drop(db);
        let db = AppDb::open(&path).unwrap();
        let rows: i64 = db.with_conn(|c| c.query_row("SELECT COUNT(*) FROM card_link", [], |r| r.get(0))).unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn list_links_both_directions() {
        let (db, t) = seeded(2);
        let id = db.with_conn(|c| add_task_link(c, t[0], t[1], TaskLinkKind::Blocks)).unwrap();
        let from_side = db.with_conn(|c| list_task_links(c, t[0])).unwrap();
        let to_side = db.with_conn(|c| list_task_links(c, t[1])).unwrap();
        assert_eq!(from_side.len(), 1);
        assert_eq!(from_side[0].id, id);
        assert!(from_side[0].outgoing);
        assert_eq!(from_side[0].other_id, t[1]);
        assert_eq!(from_side[0].other_name, "Task 1");
        assert!(!to_side[0].outgoing);
        assert_eq!(to_side[0].other_id, t[0]);
    }

    #[test]
    fn soft_deleted_cards_leave_the_graph_and_show_as_trashed() {
        let (db, t) = seeded(2);
        db.with_conn(|c| add_task_link(c, t[0], t[1], TaskLinkKind::Related)).unwrap();
        db.with_conn(|c| c.execute("UPDATE card SET deleted = 1 WHERE id = ?", [t[1]])).unwrap();
        let links = db.with_conn(|c| list_task_links(c, t[0])).unwrap();
        assert_eq!(links.len(), 1, "still listed so it can be removed");
        assert!(links[0].other_trashed);
        assert!(db.with_conn(|c| all_links(c)).unwrap().is_empty());
        let err = db.with_conn(|c| add_task_link(c, t[0], t[1], TaskLinkKind::Blocks)).unwrap_err();
        assert_eq!(err, format!("task #{} does not exist", t[1]));
    }

    /// A task on a trashed board (or in a trashed list) is gone from the graph,
    /// but its links stay visible in the Links card, marked, so they can be removed.
    #[test]
    fn trashed_board_links_leave_the_graph_but_stay_removable() {
        let db = AppDb::open(&temp_path()).unwrap();
        let (live, trashed) = db.with_conn(|c| {
            let b1 = mutate::create_board(c, "Live", None).unwrap();
            let l1 = mutate::add_list(c, b1, "L").unwrap();
            let b2 = mutate::create_board(c, "Old", None).unwrap();
            let l2 = mutate::add_list(c, b2, "L").unwrap();
            (mutate::add_task(c, l1, "Child").unwrap(), mutate::add_task(c, l2, "Old parent").unwrap())
        });
        db.with_conn(|c| add_task_link(c, trashed, live, TaskLinkKind::Parent)).unwrap();
        db.with_conn(|c| c.execute("UPDATE board SET deleted = 1 WHERE id = (SELECT board_id FROM list WHERE id = (SELECT list_id FROM card WHERE id = ?))", [trashed])).unwrap();
        assert!(db.with_conn(|c| all_links(c)).unwrap().is_empty(), "graph ignores trashed ends");
        let links = db.with_conn(|c| list_task_links(c, live)).unwrap();
        assert_eq!(links.len(), 1);
        assert!(links[0].other_trashed);
        let other = db.with_conn(|c| mutate::add_task(c, c.query_row("SELECT list_id FROM card WHERE id = ?", [live], |r| r.get::<_, i64>(0)).unwrap(), "New parent")).unwrap();
        let err = db.with_conn(|c| add_task_link(c, other, live, TaskLinkKind::Parent)).unwrap_err();
        assert_eq!(err, format!("task #{live} already has a parent (#{trashed}, in the trash)"));
    }

    #[test]
    fn remove_link_deletes_the_row() {
        let (db, t) = seeded(2);
        let id = db.with_conn(|c| add_task_link(c, t[0], t[1], TaskLinkKind::Blocks)).unwrap();
        db.with_conn(|c| remove_task_link(c, id)).unwrap();
        assert!(db.with_conn(|c| all_links(c)).unwrap().is_empty());
        assert_eq!(db.with_conn(|c| remove_task_link(c, id)).unwrap_err(), format!("link {id} does not exist"));
    }
}
