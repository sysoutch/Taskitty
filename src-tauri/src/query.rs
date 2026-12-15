//! Read-side queries that load a whole board graph from SQLite into model
//! structs. All datetimes come back as stored (ISO-8601 UTC strings).

use crate::sql::{params, Connection, Error, OptionalExtension, Row};
use std::collections::HashMap;
use taskitty_model::*;
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, TimeDelta, Timelike};

// ---------------------------------------------------------------------------
// Small row helpers (columns are guaranteed to exist by the DDL in schema.rs)
// ---------------------------------------------------------------------------

pub(crate) fn opt_str(row: &Row, i: usize) -> Result<Option<String>, Error> {
    let v: Option<String> = row.get(i)?;
    Ok(v.filter(|s| !s.is_empty()))
}

/// Workspace notes are independent of boards, matching Unity's `note` table.
pub fn list_notes(conn: &Connection) -> Result<Vec<Note>, Error> {
    let mut statement = conn.prepare("SELECT id, title, content FROM note ORDER BY rowid DESC")?;
    let rows = statement.query_map([], |row| Ok(Note { id: row.get(0)?, title: str_(row, 1)?, content: opt_str(row, 2)? }))?;
    rows.collect()
}

/// Mind map thoughts live in their own table (Rust-only extension) so they
/// never leak into the Notes view. Creation order is preserved — unlike notes,
/// which list newest first — because the canvas reads top-to-bottom like a map.
pub fn list_mindmap_thoughts(conn: &Connection) -> Result<Vec<MindMapThought>, Error> {
    let mut statement = conn.prepare("SELECT id, title, body, parent_id, x, y FROM mindmap_thought ORDER BY rowid ASC")?;
    let rows = statement.query_map([], |row| Ok(MindMapThought { id: row.get(0)?, title: str_(row, 1)?, body: opt_str(row, 2)?, parent_id: row.get(3)?, x: row.get(4)?, y: row.get(5)? }))?;
    rows.collect()
}

/// The flow chart document lives in its own single-row table (Rust-only
/// extension) so it travels with the workspace database across machines and
/// profiles instead of browser localStorage (card 64).
pub fn load_flow_chart(conn: &Connection) -> Result<Option<FlowChart>, Error> {
    conn.query_row(
        "SELECT id, title, document FROM flow_chart ORDER BY rowid ASC LIMIT 1",
        [],
        |row| Ok(FlowChart { id: row.get(0)?, title: str_(row, 1)?, document: opt_str(row, 2)? }),
    )
    .optional()
}

/// Stored inside the SQLite workspace rather than the machine-local registry.
pub fn workspace_version(conn: &Connection) -> Result<String, Error> {
    conn.query_row("SELECT value FROM workspace_setting WHERE key = 'version'", [], |row| row.get(0))
}

pub(crate) fn str_(row: &Row, i: usize) -> Result<String, Error> {
    Ok(opt_str(row, i)?.unwrap_or_default())
}

fn bool_(row: &Row, i: usize) -> Result<bool, Error> {
    let v: Option<i64> = row.get(i)?;
    Ok(v.unwrap_or(0) != 0)
}

fn int_(row: &Row, i: usize) -> Result<i64, Error> {
    let v: Option<i64> = row.get(i)?;
    Ok(v.unwrap_or(0))
}

fn opt_int(row: &Row, i: usize) -> Result<Option<i64>, Error> {
    let v: Option<i64> = row.get(i)?;
    Ok(v.filter(|&x| x != 0))
}

fn f64_(row: &Row, i: usize) -> Result<f64, Error> {
    let v: Option<f64> = row.get(i)?;
    Ok(v.unwrap_or(0.0))
}

// ---------------------------------------------------------------------------
// Boards
// ---------------------------------------------------------------------------

const BOARD_COLS: &str = "id,name,description,syncWithTrello,trelloBoardId,lastTrelloBoardChangeCheckDateTime,hasBackgroundColor,backgroundColor,moveCardOnMarkDone,moveCardOnMarkDoneToListId,moveCardOnMarkDoing,moveCardOnMarkDoingToListId,moveCardOnMarkOnHold,moveCardOnMarkOnHoldToListId,autoAssignSuggestedTags,colorCardsByFirstTag";

fn map_board_row(row: &Row) -> Result<Board, Error> {
    Ok(Board {
        id: row.get(0)?,
        name: str_(row, 1)?,
        description: opt_str(row, 2)?,
        sync_with_trello: bool_(row, 3)?,
        trello_board_id: opt_str(row, 4)?,
        last_trello_board_change_check_date_time: opt_str(row, 5)?,
        has_background_color: bool_(row, 6)?,
        background_color: opt_str(row, 7)?,
        move_card_on_mark_done: bool_(row, 8)?,
        move_card_on_mark_done_to_list_id: int_(row, 9)?,
        move_card_on_mark_doing: bool_(row, 10)?,
        move_card_on_mark_doing_to_list_id: int_(row, 11)?,
        move_card_on_mark_on_hold: bool_(row, 12)?,
        move_card_on_mark_on_hold_to_list_id: int_(row, 13)?,
        auto_assign_suggested_tags: bool_(row, 14)?,
        color_cards_by_first_tag: bool_(row, 15)?,
        ..Default::default()
    })
}

/// Free-form description of the workspace, kept in the same workspace-owned
/// table as the release version so it travels with the database file (task 283).
/// A workspace that never got the key reads as empty instead of failing the
/// settings overlay.
pub fn workspace_description(conn: &Connection) -> Result<String, Error> {
    let value: Option<String> = conn
        .query_row("SELECT value FROM workspace_setting WHERE key = 'description'", [], |row| row.get(0))
        .ok();
    Ok(value.unwrap_or_default())
}

/// All non-deleted boards (header only, no lists/tags) for the sidebar.
pub fn list_boards(conn: &Connection) -> Result<Vec<Board>, Error> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {} FROM board WHERE deleted = 0 ORDER BY position, rowid", BOARD_COLS
    ))?;
    let rows = stmt.query_map([], map_board_row)?;
    let mut out = Vec::new();
    for r in rows { out.push(r?); }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Full board load
// ---------------------------------------------------------------------------

/// Subquery matching every task that belongs to a visible list of the given
/// board (used so join tables can be filtered by board id alone).
const CARD_IDS: &str = "SELECT c.id FROM card c JOIN list l ON l.id = c.list_id WHERE l.board_id = ?1 AND l.deleted = 0 AND c.deleted = 0";

const CARD_COLS: &str = "c.id,c.trelloCardId,c.trelloCardURL,c.author_id,c.list_id,c.position,c.name,c.description,c.hasColor,c.color,c.hidden,c.done,c.released,c.doing,c.onhold,c.added_datetime,c.addedInVersion,c.edited_datetime,c.editedInVersion,c.last_activity_datetime,c.repeat,c.repeat_interval,c.repeat_unit,c.repeat_day_of_week,c.repeat_ordinal_in_month,c.repeat_month_of_year,c.repeat_endDateTime,c.hasStartDate,c.start_datetime,c.hasDueDate,c.due_datetime,c.done_datetime,c.released_datetime,c.doneInVersion,c.releasedInVersion,c.coverAttachmentId,c.useEstimatedCompletionDuration,c.minEstimatedCompletionTimeUnit,c.minEstimatedCompletionTime,c.maxEstimatedCompletionTimeUnit,c.maxEstimatedCompletionTime";

/// Maps a row selected with [`CARD_COLS`] (index layout fixed by that list).
fn map_task_row(row: &Row) -> Result<Task, Error> {
    Ok(Task {
        id: row.get(0)?,
        trello_card_id: opt_str(row, 1)?,
        trello_card_url: opt_str(row, 2)?,
        author_id: opt_int(row, 3)?,
        list_id: int_(row, 4)?,
        position: int_(row, 5)?,
        name: str_(row, 6)?,
        description: opt_str(row, 7)?,
        has_color: bool_(row, 8)?,
        color: opt_str(row, 9)?,
        hidden: bool_(row, 10)?,
        done: bool_(row, 11)?,
        released: bool_(row, 12)?,
        doing: bool_(row, 13)?,
        on_hold: bool_(row, 14)?,
        added_datetime: str_(row, 15)?,
        added_in_version: opt_str(row, 16)?,
        edited_datetime: str_(row, 17)?,
        edited_in_version: opt_str(row, 18)?,
        last_activity_datetime: str_(row, 19)?,
        repeat: bool_(row, 20)?,
        repeat_interval: int_(row, 21)?,
        repeat_unit: opt_str(row, 22)?,
        repeat_day_of_week: int_(row, 23)?,
        repeat_ordinal_in_month: int_(row, 24)?,
        repeat_month_of_year: int_(row, 25)?,
        repeat_end_date_time: opt_str(row, 26)?,
        has_start_date: bool_(row, 27)?,
        start_datetime: opt_str(row, 28)?,
        has_due_date: bool_(row, 29)?,
        due_datetime: opt_str(row, 30)?,
        done_datetime: opt_str(row, 31)?,
        released_datetime: opt_str(row, 32)?,
        done_in_version: opt_str(row, 33)?,
        released_in_version: opt_str(row, 34)?,
        cover_attachment_id: opt_int(row, 35)?,
        use_estimated_completion_duration: bool_(row, 36)?,
        min_estimated_completion_time_unit: opt_str(row, 37)?,
        min_estimated_completion_time: f64_(row, 38)?,
        max_estimated_completion_time_unit: opt_str(row, 39)?,
        max_estimated_completion_time: f64_(row, 40)?,
        ..Default::default()
    })
}

/// Loads a whole board (lists -> tasks -> checklists/todos/comments/tags/
/// milestones). Returns `Err` if the board does not exist or was deleted.
pub fn load_board(conn: &Connection, board_id: i64) -> Result<Board, Error> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {} FROM board WHERE id = ? AND deleted = 0", BOARD_COLS
    ))?;
    let board = stmt.query_row(params![board_id], map_board_row).optional()?
        .ok_or_else(|| Error::QueryReturnedNoRows)?;

    // Members (id -> display name) for comment attribution.
    let mut members: HashMap<i64, String> = HashMap::new();
    {
        let mut st = conn.prepare("SELECT id, name FROM member")?;
        let rows = st.query_map([], |r| -> Result<(i64, String), Error> { Ok((r.get(0)?, r.get(1)?)) })?;
        for row in rows {
            let (id, name) = row?;
            members.insert(id, name);
        }
    }

    // Lists -----------------------------------------------------------------
    let mut lists: Vec<List> = {
        let mut st = conn.prepare(
            "SELECT id,trelloListId,board_id,position,name,hasColor,color,hidden \
             FROM list WHERE board_id = ? AND deleted = 0 ORDER BY position, rowid")?;
        let rows = st.query_map(params![board_id], |r| {
            Ok(List {
                id: r.get(0)?,
                trello_list_id: opt_str(r, 1)?,
                board_id: int_(r, 2)?,
                position: int_(r, 3)?,
                name: str_(r, 4)?,
                has_color: bool_(r, 5)?,
                color: opt_str(r, 6)?,
                hidden: bool_(r, 7)?,
                ..Default::default()
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    // Tags --------------------------------------------------------------------
    let tags: Vec<Tag> = {
        let mut st = conn.prepare(
            "SELECT id,trelloTagId,board_id,name,color,useEstimatedCompletionDuration,\
             minEstimatedCompletionTimeUnit,minEstimatedCompletionTime,maxEstimatedCompletionTimeUnit,maxEstimatedCompletionTime \
             FROM tag WHERE board_id = ? AND deleted = 0 ORDER BY rowid")?;
        let rows = st.query_map(params![board_id], |r| {
            Ok(Tag {
                id: r.get(0)?,
                trello_tag_id: opt_str(r, 1)?,
                board_id: int_(r, 2)?,
                name: str_(r, 3)?,
                color: opt_str(r, 4)?,
                use_estimated_completion_duration: bool_(r, 5)?,
                min_estimated_completion_time_unit: opt_str(r, 6)?,
                min_estimated_completion_time: f64_(r, 7)?,
                max_estimated_completion_time_unit: opt_str(r, 8)?,
                max_estimated_completion_time: f64_(r, 9)?,
                ..Default::default()
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    // Tasks (per list, preserving display order) ------------------------------
    let mut tasks_by_list: HashMap<i64, Vec<Task>> = HashMap::new();
    {
        let mut st = conn.prepare(&format!(
            "SELECT {} FROM card c JOIN list l ON l.id = c.list_id \
             WHERE l.board_id = ? AND l.deleted = 0 AND c.deleted = 0 ORDER BY c.position, c.rowid",
            CARD_COLS))?;
        let rows = st.query_map(params![board_id], map_task_row)?;
        for row in rows {
            let t = row?;
            tasks_by_list.entry(t.list_id).or_default().push(t);
        }
    }

    // Checklists + todos -------------------------------------------------------
    let mut checklists_by_card: HashMap<i64, Vec<Checklist>> = HashMap::new();
    {
        let sql = format!(
            "SELECT id,trelloChecklistId,card_id,position,name FROM checklist \
             WHERE card_id IN ({}) ORDER BY position, rowid", CARD_IDS);
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(params![board_id], |r| {
            Ok(Checklist {
                id: r.get(0)?,
                trello_checklist_id: opt_str(r, 1)?,
                card_id: int_(r, 2)?,
                position: int_(r, 3)?,
                name: str_(r, 4)?,
                ..Default::default()
            })
        })?;
        for r in rows {
            let ck = r?;
            checklists_by_card.entry(ck.card_id).or_default().push(ck);
        }
    }

    let mut todos_by_checklist: HashMap<i64, Vec<Todo>> = HashMap::new();
    {
        let sql = format!(
            "SELECT id,checklist_id,position,name,done FROM todo \
             WHERE checklist_id IN (SELECT id FROM checklist ck WHERE ck.card_id IN ({})) \
             ORDER BY position, rowid", CARD_IDS);
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(params![board_id], |r| {
            Ok(Todo {
                id: r.get(0)?,
                checklist_id: int_(r, 1)?,
                position: int_(r, 2)?,
                name: str_(r, 3)?,
                done: bool_(r, 4)?,
            })
        })?;
        for r in rows {
            let td = r?;
            todos_by_checklist.entry(td.checklist_id).or_default().push(td);
        }
    }

    // Comments -------------------------------------------------------------------
    let mut comments_by_card: HashMap<i64, Vec<Comment>> = HashMap::new();
    {
        let sql = format!(
            "SELECT id,trelloCommentId,card_id,author_id,message,added_datetime,\
             addedInVersion,edited_datetime,editedInVersion FROM comment \
             WHERE card_id IN ({}) ORDER BY rowid", CARD_IDS);
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(params![board_id], |r| {
            Ok(Comment {
                id: r.get(0)?,
                trello_comment_id: opt_str(r, 1)?,
                card_id: int_(r, 2)?,
                author_id: opt_int(r, 3)?,
                message: str_(r, 4)?,
                added_datetime: str_(r, 5)?,
                added_in_version: opt_str(r, 6)?,
                edited_datetime: str_(r, 7)?,
                edited_in_version: opt_str(r, 8)?,
                ..Default::default()
            })
        })?;
        for r in rows {
            let mut c = r?;
            if let Some(aid) = c.author_id {
                c.author_name = members.get(&aid).cloned();
            }
            comments_by_card.entry(c.card_id).or_default().push(c);
        }
    }

    // Tags on cards ------------------------------------------------------------------
    let mut tags_by_card: HashMap<i64, Vec<Tag>> = HashMap::new();
    {
        let sql = format!(
            "SELECT ct.card_id, t.id, t.trelloTagId, t.name, t.color \
             FROM card_tag ct JOIN tag t ON t.id = ct.tag_id \
             WHERE ct.deleted = 0 AND t.board_id = ? AND t.deleted = 0 ORDER BY ct.id");
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(params![board_id], |r| {
            Ok((int_(r, 0)?, Tag {
                id: r.get(1)?,
                trello_tag_id: opt_str(r, 2)?,
                name: str_(r, 3)?,
                color: opt_str(r, 4)?,
                has_color: true,
                ..Default::default()
            }))
        })?;
        for r in rows {
            let (card_id, tag) = r?;
            tags_by_card.entry(card_id).or_default().push(tag);
        }
    }

    // Milestone links -----------------------------------------------------------------
    let mut milestones_by_card: HashMap<i64, Vec<Milestone>> = HashMap::new();
    {
        let sql = format!(
            "SELECT cm.card_id, m.id, m.category_id, m.name, m.description,\
             m.hasDueDate,m.due_datetime,m.done \
             FROM card_milestone cm JOIN milestone m ON m.id = cm.milestone_id \
             WHERE cm.card_id IN ({}) ORDER BY m.rowid", CARD_IDS);
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(params![board_id], |r| {
            Ok((int_(r, 0)?, Milestone {
                id: r.get(1)?,
                category_id: int_(r, 2)?,
                name: str_(r, 3)?,
                description: opt_str(r, 4)?,
                has_due_date: bool_(r, 5)?,
                due_datetime: opt_str(r, 6)?,
                done: bool_(r, 7)?,
                ..Default::default()
            }))
        })?;
        for r in rows {
            let (card_id, m) = r?;
            milestones_by_card.entry(card_id).or_default().push(m);
        }
    }

    // Card members -----------------------------------------------------------------------
    let mut members_by_card: HashMap<i64, Vec<Member>> = HashMap::new();
    {
        let sql = format!(
            "SELECT cm.card_id, mem.id, mem.trelloMemberId, mem.name, mem.description \
             FROM card_member cm JOIN member mem ON mem.id = cm.member_id \
             WHERE cm.card_id IN ({}) ORDER BY mem.rowid", CARD_IDS);
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(params![board_id], |r| {
            Ok((int_(r, 0)?, Member {
                id: r.get(1)?,
                trello_member_id: opt_str(r, 2)?,
                name: str_(r, 3)?,
                description: opt_str(r, 4)?,
                ..Default::default()
            }))
        })?;
        for r in rows {
            let (card_id, mem) = r?;
            members_by_card.entry(card_id).or_default().push(mem);
        }
    }

    // Board members (board_member links) -----------------------------------------
    let board_members: Vec<Member> = {
        let mut st = conn.prepare(
            "SELECT mem.id, mem.trelloMemberId, mem.name, mem.description \
             FROM board_member bm JOIN member mem ON mem.id = bm.member_id \
             WHERE bm.board_id = ? ORDER BY mem.rowid")?;
        let rows = st.query_map(params![board_id], |r| {
            Ok(Member {
                id: r.get(0)?,
                trello_member_id: opt_str(r, 1)?,
                name: str_(r, 2)?,
                description: opt_str(r, 3)?,
                ..Default::default()
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    // Attach everything to the tasks ---------------------------------------------------
    for tasks in tasks_by_list.values_mut() {
        for t in tasks.iter_mut() {
            t.checklists = checklists_by_card.remove(&t.id).unwrap_or_default();
            for ck in t.checklists.iter_mut() {
                ck.todos = todos_by_checklist.remove(&ck.id).unwrap_or_default();
            }
            t.comments = comments_by_card.remove(&t.id).unwrap_or_default();
            t.tags = tags_by_card.remove(&t.id).unwrap_or_default();
            t.milestones = milestones_by_card.remove(&t.id).unwrap_or_default();
            t.members = members_by_card.remove(&t.id).unwrap_or_default();
        }
    }

    // Attach tasks to their lists, then the board ------------------------------------
    let mut counts: HashMap<i64, i64> = HashMap::new();
    {
        let mut st = conn.prepare(
            "SELECT list_id, COUNT(*) FROM card WHERE deleted = 0 \
             AND list_id IN (SELECT id FROM list WHERE board_id = ?1) GROUP BY list_id",
        )?;
        let rows = st.query_map(params![board_id], |r| Ok((int_(r, 0)?, int_(r, 1)?)))?;
        for row in rows { let (list_id, n) = row?; counts.insert(list_id, n); }
    }
    let mut board = board;
    for list in lists.iter_mut() {
        list.tasks = tasks_by_list.remove(&list.id).unwrap_or_default();
        list.task_total = counts.get(&list.id).copied().unwrap_or(0);
    }
    board.lists = lists;
    board.tags = tags;
    board.members = board_members;


    Ok(board)
}

// ---------------------------------------------------------------------------
// Bounded board loads (lazy pagination)
//
// Large boards are not kept fully in memory by the desktop app. `board_lists`
// returns layout metadata only, and the frontend then fetches per-list pages
// (`list_page`, dense positions in stable display order) or single cards
// (`task_detail`) on demand. All of these attach exactly the same nested data
// as `load_board`, scoped to the rows actually returned — covers stay separate
// lazy assets (`card_cover`).
// ---------------------------------------------------------------------------

/// Member id → display name (comment attribution), mirroring `load_board`.
fn member_names(conn: &Connection) -> Result<HashMap<i64, String>, Error> {
    let mut st = conn.prepare("SELECT id, name FROM member")?;
    let rows = st.query_map([], |r| -> Result<(i64, String), Error> { Ok((r.get(0)?, r.get(1)?)) })?;
    let mut out: HashMap<i64, String> = HashMap::new();
    for row in rows { let (id, name) = row?; out.insert(id, name); }
    Ok(out)
}

/// Attaches checklists/todos/comments/tags/milestones/members to `tasks`,
/// scoped to exactly those card ids. One query per relation with a dynamic
/// `IN` list — cheap for the small page sizes the frontend requests.
fn attach_task_details(conn: &Connection, tasks: &mut [Task]) -> Result<(), Error> {
    if tasks.is_empty() {
        return Ok(());
    }
    let placeholders = (1..=tasks.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(",");
    let ids: Vec<i64> = tasks.iter().map(|t| t.id).collect();
    let args = crate::sql::params_from_iter(ids.iter().copied());

    // Checklists + todos -----------------------------------------------------
    let mut checklists_by_card: HashMap<i64, Vec<Checklist>> = HashMap::new();
    {
        let sql = format!(
            "SELECT id,trelloChecklistId,card_id,position,name FROM checklist \
             WHERE card_id IN ({placeholders}) ORDER BY position, rowid");
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(args.clone(), |r| {
            Ok(Checklist { id: r.get(0)?, trello_checklist_id: opt_str(r, 1)?, card_id: int_(r, 2)?, position: int_(r, 3)?, name: str_(r, 4)?, ..Default::default() })
        })?;
        for r in rows { let ck = r?; checklists_by_card.entry(ck.card_id).or_default().push(ck); }
    }

    let mut todos_by_checklist: HashMap<i64, Vec<Todo>> = HashMap::new();
    if !checklists_by_card.is_empty() {
        let checklist_ids: Vec<i64> = checklists_by_card.values().flat_map(|v| v.iter()).map(|c| c.id).collect();
        let ck_ph = (1..=checklist_ids.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT id,checklist_id,position,name,done FROM todo \
             WHERE checklist_id IN ({ck_ph}) ORDER BY position, rowid");
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(crate::sql::params_from_iter(checklist_ids.into_iter()), |r| {
            Ok(Todo { id: r.get(0)?, checklist_id: int_(r, 1)?, position: int_(r, 2)?, name: str_(r, 3)?, done: bool_(r, 4)? })
        })?;
        for r in rows { let td = r?; todos_by_checklist.entry(td.checklist_id).or_default().push(td); }
    }

    // Comments -----------------------------------------------------------------
    let members = member_names(conn)?;
    let mut comments_by_card: HashMap<i64, Vec<Comment>> = HashMap::new();
    {
        let sql = format!(
            "SELECT id,trelloCommentId,card_id,author_id,message,added_datetime,\
             addedInVersion,edited_datetime,editedInVersion FROM comment \
             WHERE card_id IN ({placeholders}) ORDER BY rowid");
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(args.clone(), |r| {
            Ok(Comment { id: r.get(0)?, trello_comment_id: opt_str(r, 1)?, card_id: int_(r, 2)?, author_id: opt_int(r, 3)?, message: str_(r, 4)?, added_datetime: str_(r, 5)?, added_in_version: opt_str(r, 6)?, edited_datetime: str_(r, 7)?, edited_in_version: opt_str(r, 8)?, ..Default::default() })
        })?;
        for r in rows {
            let mut c = r?;
            if let Some(aid) = c.author_id { c.author_name = members.get(&aid).cloned(); }
            comments_by_card.entry(c.card_id).or_default().push(c);
        }
    }

    // Tags on cards --------------------------------------------------------------
    let mut tags_by_card: HashMap<i64, Vec<Tag>> = HashMap::new();
    {
        let sql = format!(
            "SELECT ct.card_id, t.id, t.trelloTagId, t.name, t.color \
             FROM card_tag ct JOIN tag t ON t.id = ct.tag_id \
             WHERE ct.card_id IN ({placeholders}) AND ct.deleted = 0 AND t.deleted = 0 ORDER BY ct.id");
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(args.clone(), |r| {
            Ok((int_(r, 0)?, Tag { id: r.get(1)?, trello_tag_id: opt_str(r, 2)?, name: str_(r, 3)?, color: opt_str(r, 4)?, has_color: true, ..Default::default() }))
        })?;
        for r in rows { let (card_id, tag) = r?; tags_by_card.entry(card_id).or_default().push(tag); }
    }

    // Milestone links ------------------------------------------------------------
    let mut milestones_by_card: HashMap<i64, Vec<Milestone>> = HashMap::new();
    {
        let sql = format!(
            "SELECT cm.card_id, m.id, m.category_id, m.name, m.description,\
             m.hasDueDate,m.due_datetime,m.done \
             FROM card_milestone cm JOIN milestone m ON m.id = cm.milestone_id \
             WHERE cm.card_id IN ({placeholders}) ORDER BY m.rowid");
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(args.clone(), |r| {
            Ok((int_(r, 0)?, Milestone { id: r.get(1)?, category_id: int_(r, 2)?, name: str_(r, 3)?, description: opt_str(r, 4)?, has_due_date: bool_(r, 5)?, due_datetime: opt_str(r, 6)?, done: bool_(r, 7)?, ..Default::default() }))
        })?;
        for r in rows { let (card_id, m) = r?; milestones_by_card.entry(card_id).or_default().push(m); }
    }

    // Card members ------------------------------------------------------------------
    let mut members_by_card: HashMap<i64, Vec<Member>> = HashMap::new();
    {
        let sql = format!(
            "SELECT cm.card_id, mem.id, mem.trelloMemberId, mem.name, mem.description \
             FROM card_member cm JOIN member mem ON mem.id = cm.member_id \
             WHERE cm.card_id IN ({placeholders}) ORDER BY mem.rowid");
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(args.clone(), |r| {
            Ok((int_(r, 0)?, Member { id: r.get(1)?, trello_member_id: opt_str(r, 2)?, name: str_(r, 3)?, description: opt_str(r, 4)?, ..Default::default() }))
        })?;
        for r in rows { let (card_id, mem) = r?; members_by_card.entry(card_id).or_default().push(mem); }
    }

    // Attach everything ------------------------------------------------------------
    for t in tasks.iter_mut() {
        t.checklists = checklists_by_card.remove(&t.id).unwrap_or_default();
        for ck in t.checklists.iter_mut() {
            ck.todos = todos_by_checklist.remove(&ck.id).unwrap_or_default();
        }
        t.comments = comments_by_card.remove(&t.id).unwrap_or_default();
        t.tags = tags_by_card.remove(&t.id).unwrap_or_default();
        t.milestones = milestones_by_card.remove(&t.id).unwrap_or_default();
        t.members = members_by_card.remove(&t.id).unwrap_or_default();
    }
    Ok(())
}

/// Loads the full board graph and renders a Markdown export for `scope` +
/// `format`. Shared by the Tauri command, the local API route and the dev
/// server so a GUI, API or CLI export of the same scope + filter is identical.
///
/// - [`ExportFormat::Single`] → one combined file (the historical behavior).
/// - [`ExportFormat::Lists`] → one `(filename, markdown)` pair per visible list;
///   only meaningful for board scope (list/task scopes fall back to single).
/// - [`ExportScope::Workspace`] (task 6) ignores `board_id`/`list_id`/`task_id`
///   and exports every board of the database.
/// - [`ExportScope::Changelog`] renders a changelog/progress report showing task
///   state changes over time, respecting all filter fields including date range.
pub fn markdown_export(
    conn: &Connection,
    board_id: i64,
    scope: ExportScope,
    format: ExportFormat,
    list_id: Option<i64>,
    task_id: Option<i64>,
    filter: &CardFilter,
) -> Result<Vec<(String, String)>, String> {
    let now_iso = crate::db::now_utc();
    // Workspace scope spans the whole database, so it loads every board instead of one.
    if matches!(scope, ExportScope::Workspace) {
        let layout = list_boards(conn).map_err(|e| e.to_string())?;
        let mut boards = Vec::with_capacity(layout.len());
        for meta in &layout {
            boards.push(load_board(conn, meta.id).map_err(|e| e.to_string())?);
        }
        return Ok(taskitty_model::markdown::render_workspace(&boards, format, filter, &now_iso));
    }
    let board = load_board(conn, board_id).map_err(|e| e.to_string())?;
    match (scope, format) {
        (ExportScope::Board, ExportFormat::Lists) => Ok(taskitty_model::markdown::render_board_lists(&board, filter, &now_iso)),
        (ExportScope::Changelog, _) => {
            // Changelog always produces a single file regardless of format.
            let markdown = taskitty_model::markdown::render_changelog(&board, filter, &now_iso);
            Ok(vec![(format!("changelog-board-{board_id}.md"), markdown)])
        }
        _ => {
            let markdown = taskitty_model::markdown::render_scope(&board, scope, list_id, task_id, filter, &now_iso)?;
            let filename = match scope {
                ExportScope::Board => format!("board-{board_id}.md"),
                ExportScope::List => format!("list-{}.md", list_id.unwrap_or(0)),
                ExportScope::Task => format!("task-{}.md", task_id.unwrap_or(0)),
                // Workspace returns above; keep the match exhaustive.
                ExportScope::Workspace => unreachable!("workspace scope is handled before this point"),
                ExportScope::Changelog => unreachable!("changelog scope is handled by its own arm above"),
            };
            Ok(vec![(filename, markdown)])
        }
    }
}

/// Board layout metadata: the board row, its lists in display order (each with
/// an authoritative `task_total` but no tasks) and its tag definitions. This is
/// what a lazy open fetches first — small even for boards with thousands of
/// cards.
pub fn board_lists(conn: &Connection, board_id: i64) -> Result<Board, Error> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {} FROM board WHERE id = ? AND deleted = 0", BOARD_COLS
    ))?;
    let mut board = stmt.query_row(params![board_id], map_board_row).optional()?
        .ok_or_else(|| Error::QueryReturnedNoRows)?;

    // Lists + authoritative per-list task counts.
    let lists: Vec<List> = {
        let mut st = conn.prepare(
            "SELECT id,trelloListId,board_id,position,name,hasColor,color,hidden,\
             (SELECT COUNT(*) FROM card c WHERE c.list_id = list.id AND c.deleted = 0) \
             FROM list WHERE board_id = ? AND deleted = 0 ORDER BY position, rowid"
        )?;
        let rows = st.query_map(params![board_id], |r| {
            Ok(List { id: r.get(0)?, trello_list_id: opt_str(r, 1)?, board_id: int_(r, 2)?, position: int_(r, 3)?, name: str_(r, 4)?, has_color: bool_(r, 5)?, color: opt_str(r, 6)?, hidden: bool_(r, 7)?, task_total: int_(r, 8)?, ..Default::default() })
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    // Tags (board-level definitions — small even on busy boards).
    let tags: Vec<Tag> = {
        let mut st = conn.prepare(
            "SELECT id,trelloTagId,board_id,name,color,useEstimatedCompletionDuration,\
             minEstimatedCompletionTimeUnit,minEstimatedCompletionTime,maxEstimatedCompletionTimeUnit,maxEstimatedCompletionTime \
             FROM tag WHERE board_id = ? AND deleted = 0 ORDER BY rowid"
        )?;
        let rows = st.query_map(params![board_id], |r| {
            Ok(Tag { id: r.get(0)?, trello_tag_id: opt_str(r, 1)?, board_id: int_(r, 2)?, name: str_(r, 3)?, color: opt_str(r, 4)?, use_estimated_completion_duration: bool_(r, 5)?, min_estimated_completion_time_unit: opt_str(r, 6)?, min_estimated_completion_time: f64_(r, 7)?, max_estimated_completion_time_unit: opt_str(r, 8)?, max_estimated_completion_time: f64_(r, 9)?, ..Default::default() })
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    board.lists = lists;
    board.tags = tags;
    Ok(board)
}

/// One page of `list_id`'s tasks: the dense-position slice `[offset, offset+limit)`
/// in display order (`position, rowid`), fully detailed (checklists/todos/
/// comments/tags/milestones/members). Returns a [`List`] whose `tasks` holds the
/// page and whose `task_total` is authoritative — the frontend uses it to know
/// when a list is exhausted. `limit <= 0` requests metadata only (no tasks), so
/// callers can probe counts without pulling card rows into memory.
pub fn list_page(conn: &Connection, list_id: i64, offset: i64, limit: i64) -> Result<List, Error> {
    let (list_row, total): (List, i64) = conn.query_row(
        "SELECT id,trelloListId,board_id,position,name,hasColor,color,hidden,\
         (SELECT COUNT(*) FROM card c WHERE c.list_id = list.id AND c.deleted = 0) \
         FROM list WHERE id = ? AND deleted = 0",
        params![list_id],
        |r| {
            Ok((List { id: r.get(0)?, trello_list_id: opt_str(r, 1)?, board_id: int_(r, 2)?, position: int_(r, 3)?, name: str_(r, 4)?, has_color: bool_(r, 5)?, color: opt_str(r, 6)?, hidden: bool_(r, 7)?, ..Default::default() }, int_(r, 8)?))
        },
    )?;

    let offset = offset.max(0);
    let mut tasks: Vec<Task> = vec![];
    if limit > 0 && offset < total {
        let limit = limit.min(total - offset);
        let mut st = conn.prepare(&format!(
            "SELECT {} FROM card c WHERE c.list_id = ? AND c.deleted = 0 ORDER BY c.position, c.rowid LIMIT ? OFFSET ?",
            CARD_COLS
        ))?;
        let rows = st.query_map(params![list_id, limit, offset], map_task_row)?;
        for r in rows { tasks.push(r?); }
    }
    attach_task_details(conn, &mut tasks)?;

    Ok(List { id: list_row.id, trello_list_id: list_row.trello_list_id.clone(), board_id: list_row.board_id, position: list_row.position, name: list_row.name.clone(), has_color: list_row.has_color, color: list_row.color.clone(), hidden: list_row.hidden, tasks, task_total: total, match_total: None })
}

/// Cards read per batch while a filtered page scans its list. Bounds the
/// memory of one filtered page request no matter how long the list is.
const FILTER_SCAN_BATCH: i64 = 200;

/// [`list_page`] with an optional row filter (board filter + column search).
/// Without an active filter it is exactly [`list_page`]. With one, the list is
/// scanned in batches of [`FILTER_SCAN_BATCH`] cards in display order; only
/// matching cards count, so `offset`/`limit` index the *matching* cards and
/// `match_total` says how many there are. Only the requested page is kept,
/// so a search over thousands of cards never holds more than one batch plus
/// one page in memory, and matches deep in a list are found without the
/// frontend paging through everything before them.
pub fn list_page_filtered(
    conn: &Connection,
    list_id: i64,
    offset: i64,
    limit: i64,
    filter: Option<&PageFilter>,
    now_iso: &str,
) -> Result<List, Error> {
    let Some(filter) = filter.filter(|f| f.is_active()) else {
        return list_page(conn, list_id, offset, limit);
    };
    // Metadata only: list row + authoritative unfiltered total.
    let mut page = list_page(conn, list_id, 0, 0)?;
    let offset = offset.max(0) as usize;
    let limit = limit.max(0) as usize;
    let mut matched: usize = 0;
    let mut tasks: Vec<Task> = Vec::with_capacity(limit.min(FILTER_SCAN_BATCH as usize));
    let mut st = conn.prepare(&format!(
        "SELECT {} FROM card c WHERE c.list_id = ? AND c.deleted = 0 ORDER BY c.position, c.rowid LIMIT ? OFFSET ?",
        CARD_COLS
    ))?;
    let mut scanned: i64 = 0;
    while scanned < page.task_total {
        let mut batch: Vec<Task> = st
            .query_map(params![list_id, FILTER_SCAN_BATCH, scanned], map_task_row)?
            .collect::<Result<_, _>>()?;
        if batch.is_empty() {
            break;
        }
        scanned += batch.len() as i64;
        // Search reaches checklists, comments and tags, so matching needs details.
        attach_task_details(conn, &mut batch)?;
        for task in batch {
            if !filter.matches(&task, now_iso) {
                continue;
            }
            if matched >= offset && tasks.len() < limit {
                tasks.push(task);
            }
            matched += 1;
        }
    }
    page.tasks = tasks;
    page.match_total = Some(matched as i64);
    Ok(page)
}

/// A single non-deleted card with all nested data attached — the shared
/// detail-attachment path for paged board cards and editor/detail opens.
pub fn task_detail(conn: &Connection, task_id: i64) -> Result<Task, Error> {
    let mut st = conn.prepare(&format!(
        "SELECT {} FROM card c WHERE c.id = ? AND c.deleted = 0", CARD_COLS
    ))?;
    let mut tasks = vec![st.query_row(params![task_id], map_task_row)?];
    attach_task_details(conn, &mut tasks)?;
    Ok(tasks.into_iter().next().unwrap())
}

/// The card that owns comment `comment_id` (Ctrl+G "Go to" comment targets).
/// Comments are never soft-deleted, so a missing row means the id is unknown.
pub fn find_task_for_comment(conn: &Connection, comment_id: i64) -> Result<i64, Error> {
    conn.query_row("SELECT card_id FROM comment WHERE id = ?", params![comment_id], |r| r.get(0))
}

/// Every place member `member_id` is @mentioned in the active workspace — a
/// derived scan of card titles/descriptions, checklist names/items and comments.
/// Matching follows [`taskitty_model::text_mentions`] so this always agrees with
/// what the frontend renders as a mention link. Rows come back newest first:
/// ISO-8601 UTC timestamps compare chronologically, rows without one sort last.
pub fn get_member_mentions(conn: &Connection, member_id: i64) -> Result<Vec<MentionEntry>, Error> {
    let name = conn.query_row("SELECT name FROM member WHERE id = ?", params![member_id], |r| r.get::<_, String>(0))?;
    if name.trim().is_empty() {
        return Ok(Vec::new()); // blank names never match (see text_mentions)
    }

    let mut entries: Vec<MentionEntry> = Vec::new();

    // Card titles + descriptions -------------------------------------------
    {
        let sql = "SELECT c.id, c.name, c.description, c.last_activity_datetime, l.name, b.name \
                  FROM card c JOIN list l ON l.id = c.list_id JOIN board b ON b.id = l.board_id \
                  WHERE c.deleted = 0 AND l.deleted = 0 AND b.deleted = 0";
        let mut st = conn.prepare(sql)?;
        let rows = st.query_map([], |r| {
            Ok((int_(r, 0)?, str_(r, 1)?, opt_str(r, 2)?, opt_str(r, 3)?, str_(r, 4)?, str_(r, 5)?))
        })?;
        for row in rows {
            let (task_id, title, desc, ts, list_name, board_name) = row?;
            if text_mentions(&title, &name) {
                entries.push(MentionEntry {
                    kind: "title".into(), task_id, task_name: title.clone(),
                    list_name: Some(list_name.clone()), board_name: Some(board_name.clone()),
                    text: mention_snippet(&title, &name), timestamp: ts.clone(),
                });
            }
            if let Some(d) = &desc {
                if text_mentions(d, &name) {
                    entries.push(MentionEntry {
                        kind: "description".into(), task_id, task_name: title.clone(),
                        list_name: Some(list_name.clone()), board_name: Some(board_name.clone()),
                        text: mention_snippet(d, &name), timestamp: ts.clone(),
                    });
                }
            }
        }
    }

    // Checklist names + todo items ------------------------------------------
    {
        let sql = "SELECT ck.card_id, ck.name, c.last_activity_datetime, l.name, b.name \
                  FROM checklist ck JOIN card c ON c.id = ck.card_id \
                  JOIN list l ON l.id = c.list_id JOIN board b ON b.id = l.board_id \
                  WHERE c.deleted = 0 AND l.deleted = 0 AND b.deleted = 0";
        let mut st = conn.prepare(sql)?;
        let rows = st.query_map([], |r| {
            Ok((int_(r, 0)?, str_(r, 1)?, opt_str(r, 2)?, str_(r, 3)?, str_(r, 4)?))
        })?;
        for row in rows {
            let (task_id, ck_name, ts, list_name, board_name) = row?;
            if text_mentions(&ck_name, &name) {
                entries.push(MentionEntry {
                    kind: "checklist".into(), task_id, task_name: String::new(),
                    list_name: Some(list_name), board_name: Some(board_name),
                    text: mention_snippet(&ck_name, &name), timestamp: ts,
                });
            }
        }
    }
    {
        let sql = "SELECT ck.card_id, t.name, c.last_activity_datetime, l.name, b.name \
                  FROM todo t JOIN checklist ck ON ck.id = t.checklist_id \
                  JOIN card c ON c.id = ck.card_id \
                  JOIN list l ON l.id = c.list_id JOIN board b ON b.id = l.board_id \
                  WHERE c.deleted = 0 AND l.deleted = 0 AND b.deleted = 0";
        let mut st = conn.prepare(sql)?;
        let rows = st.query_map([], |r| {
            Ok((int_(r, 0)?, str_(r, 1)?, opt_str(r, 2)?, str_(r, 3)?, str_(r, 4)?))
        })?;
        for row in rows {
            let (task_id, todo_name, ts, list_name, board_name) = row?;
            if text_mentions(&todo_name, &name) {
                entries.push(MentionEntry {
                    kind: "checklist".into(), task_id, task_name: String::new(),
                    list_name: Some(list_name), board_name: Some(board_name),
                    text: mention_snippet(&todo_name, &name), timestamp: ts,
                });
            }
        }
    }

    // Comments ----------------------------------------------------------------
    {
        let sql = "SELECT cm.card_id, c.name, cm.message, COALESCE(cm.edited_datetime, cm.added_datetime), l.name, b.name \
                  FROM comment cm JOIN card c ON c.id = cm.card_id \
                  JOIN list l ON l.id = c.list_id JOIN board b ON b.id = l.board_id \
                  WHERE c.deleted = 0 AND l.deleted = 0 AND b.deleted = 0";
        let mut st = conn.prepare(sql)?;
        let rows = st.query_map([], |r| {
            Ok((int_(r, 0)?, str_(r, 1)?, str_(r, 2)?, opt_str(r, 3)?, str_(r, 4)?, str_(r, 5)?))
        })?;
        for row in rows {
            let (task_id, task_name, message, ts, list_name, board_name) = row?;
            if text_mentions(&message, &name) {
                entries.push(MentionEntry {
                    kind: "comment".into(), task_id, task_name: task_name.clone(),
                    list_name: Some(list_name), board_name: Some(board_name),
                    text: mention_snippet(&message, &name), timestamp: ts,
                });
            }
        }
    }

    // Newest first; rows without a timestamp sort last. Task id + kind break
    // ties deterministically so the list is stable across refreshes.
    entries.sort_by(|a, b| {
        let by_ts = match (&a.timestamp, &b.timestamp) {
            (Some(x), Some(y)) => y.cmp(x),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        };
        by_ts.then_with(|| a.task_id.cmp(&b.task_id)).then_with(|| a.kind.cmp(&b.kind))
    });

    Ok(entries)
}

/// A short excerpt of `text` centred on its first mention of `name` — what a
/// Mentions row shows without opening the card (the full text when it fits).
fn mention_snippet(text: &str, name: &str) -> String {
    const MAX_CHARS: usize = 120;
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= MAX_CHARS {
        return text.to_string();
    }
    // Centre the excerpt on the mention: up to 50 chars before it, then fill
    // the remainder after. (Callers only invoke this for matching rows.)
    let (s, _) = find_mention_range(text, name).unwrap_or((0, 0));
    let s_chars = text[..s].chars().count();
    let start = s_chars.saturating_sub(50);
    let end = (start + MAX_CHARS).min(chars.len());
    chars[start..end].iter().collect()
}

// ---------------------------------------------------------------------------
// Milestones (global — Unity's milestones panel spans all boards)
// ---------------------------------------------------------------------------

/// All milestone categories with their nested milestones, plus per-milestone
/// card counts (`card_milestone` → `card`). Mirrors the data Unity's
/// `UR_TkMilestonesPanel` renders from `taskitty.MilestoneCategories`.
pub fn load_milestones(conn: &Connection) -> Result<Vec<MilestoneCategory>, Error> {
    let mut cat_stmt = conn.prepare(
        "SELECT id, name, hasColor, color FROM milestonecategory ORDER BY rowid",
    )?;
    let categories: Vec<(i64, String, bool, Option<String>)> = {
        let rows = cat_stmt.query_map([], |r| {
            Ok((r.get(0)?, str_(r, 1)?, bool_(r, 2)?, opt_str(r, 3)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    // Linked-card counts per milestone (one aggregate pass).
    let mut count_stmt = conn.prepare(
        "SELECT cm.milestone_id, COUNT(*), COALESCE(SUM(c.done), 0) \
         FROM card_milestone cm JOIN card c ON c.id = cm.card_id AND c.deleted = 0 \
         GROUP BY cm.milestone_id",
    )?;
    let counts: HashMap<i64, (i64, i64)> = {
        let rows = count_stmt.query_map([], |r| {
            Ok((int_(r, 0)?, (int_(r, 1)?, int_(r, 2)?)))
        })?;
        rows.collect::<Result<HashMap<_, _>, _>>()?
    };

    let mut ms_stmt = conn.prepare(
        "SELECT id, category_id, name, description, hasDueDate, due_datetime, done \
         FROM milestone ORDER BY rowid",
    )?;
    let milestones: Vec<Milestone> = {
        let rows = ms_stmt.query_map([], |r| {
            Ok(Milestone {
                id: r.get(0)?,
                category_id: int_(r, 1)?,
                name: str_(r, 2)?,
                description: opt_str(r, 3)?,
                has_due_date: bool_(r, 4)?,
                due_datetime: opt_str(r, 5)?,
                done: bool_(r, 6)?,
                ..Default::default()
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            let mut ms = r?;
            if let Some((total, done)) = counts.get(&ms.id) {
                ms.task_count = *total;
                ms.done_task_count = *done;
            }
            out.push(ms);
        }
        out
    };

    Ok(categories
        .into_iter()
        .map(|(id, name, has_color, color)| MilestoneCategory {
            id,
            name,
            has_color,
            color,
            milestones: milestones.iter().filter(|ms| ms.category_id == id).cloned().collect(),
        })
        .collect())
}

// ---------------------------------------------------------------------------
// Calendar (Unity: UR_TkCalendarViewPanel / UR_TkDateTimePanel)
// ---------------------------------------------------------------------------

/// Every non-deleted card whose start, due, added, done or released date falls
/// inside `[from, to)` (ISO-8601 UTC strings), with the board and list it lives
/// in. Optionally narrowed by board ids, tag ids and member ids: an empty slice
/// means "no restriction" for that dimension, and several set dimensions combine
/// with AND (a card must match every one). The frontend buckets them per day for
/// the calendar grid and decides which of the five date fields actually draw a
/// chip (calendar date-field filter).
///
/// In addition to the card rows (plus their recurrence occurrences, task 85),
/// the result carries one row per milestone whose due date falls inside the
/// range (task 84) — see [`milestone_rows`]. Milestones are workspace-level
/// planning items with no board/tag/member of their own, so the scope filters
/// narrow only the card rows.
pub fn calendar_tasks(
    conn: &Connection,
    from: &str,
    to: &str,
    board_ids: &[i64],
    tag_ids: &[i64],
    member_ids: &[i64],
) -> Result<Vec<CalendarTask>, Error> {
    let mut where_sql = String::from(
        "WHERE c.deleted = 0 AND ( \
            (c.hasStartDate = 1 AND c.start_datetime >= ?1 AND c.start_datetime < ?2) \
         OR (c.hasDueDate = 1 AND c.due_datetime >= ?1 AND c.due_datetime < ?2) \
         OR (c.added_datetime IS NOT NULL AND c.added_datetime >= ?1 AND c.added_datetime < ?2) \
         OR (c.done_datetime IS NOT NULL AND c.done_datetime >= ?1 AND c.done_datetime < ?2) \
         OR (c.released_datetime IS NOT NULL AND c.released_datetime >= ?1 AND c.released_datetime < ?2))",
    );

    // Scope filters: each non-empty dimension appends one clause plus its id list
    // to the parameter vector, in order.
    let mut params: Vec<Box<dyn crate::sql::ToSql>> =
        vec![Box::new(from.to_string()), Box::new(to.to_string())];
    append_scope_clauses(&mut where_sql, &mut params, board_ids, tag_ids, member_ids);

    let sql = format!(
        "SELECT c.id, b.id, b.name, l.name, c.name, c.hasColor, c.color, c.done, \
                c.hasStartDate, c.start_datetime, c.hasDueDate, c.due_datetime, \
                c.added_datetime, c.done_datetime, c.released_datetime \
         FROM card c \
         JOIN list l ON l.id = c.list_id AND l.deleted = 0 \
         JOIN board b ON b.id = l.board_id AND b.deleted = 0 \
         {where_sql} \
         ORDER BY COALESCE(c.start_datetime, c.due_datetime), c.rowid"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(crate::sql::params_from_iter(params), |r| {
        Ok(CalendarTask {
            id: r.get(0)?,
            board_id: int_(r, 1)?,
            board_name: str_(r, 2)?,
            list_name: str_(r, 3)?,
            name: str_(r, 4)?,
            has_color: bool_(r, 5)?,
            color: opt_str(r, 6)?,
            done: bool_(r, 7)?,
            has_start_date: bool_(r, 8)?,
            start_datetime: opt_str(r, 9)?,
            has_due_date: bool_(r, 10)?,
            due_datetime: opt_str(r, 11)?,
            added_datetime: opt_str(r, 12)?,
            done_datetime: opt_str(r, 13)?,
            released_datetime: opt_str(r, 14)?,
            is_occurrence: false, // real card row — occurrences are synthesized below
            is_milestone: false, // milestone rows are appended after the query
        })
    })?;
    let mut tasks = rows.collect::<Result<Vec<_>, _>>()?;
    // Recurring cards (task 85): expand each card's recurrence rule into one
    // extra row per occurrence inside [from, to). The anchor row above already
    // covers the card's own date, so expansion skips it.
    tasks.extend(recurring_occurrences(conn, from, to, board_ids, tag_ids, member_ids)?);
    // Milestone deadlines (task 84): one extra row per milestone due in range.
    tasks.extend(milestone_rows(conn, from, to)?);
    Ok(tasks)
}

/// One [`CalendarTask`] row per milestone whose due date falls inside
/// `[from, to)` (task 84). Milestones are workspace-level planning items — they
/// belong to no board and carry no tags or members — so the card scope filters
/// do not apply; their deadlines always surface on the calendar. The category
/// name is carried in `board_name` (with an empty `list_name`) so tooltips and
/// the agenda show where the milestone lives, and only the due field is set so
/// exactly one chip draws per milestone day.
fn milestone_rows(conn: &Connection, from: &str, to: &str) -> Result<Vec<CalendarTask>, Error> {
    let sql = "SELECT m.id, COALESCE(mc.name, ''), m.name, m.due_datetime, m.done \
               FROM milestone m \
               LEFT JOIN milestonecategory mc ON mc.id = m.category_id \
               WHERE m.hasDueDate = 1 AND m.due_datetime IS NOT NULL \
                 AND m.due_datetime >= ?1 AND m.due_datetime < ?2 \
               ORDER BY m.due_datetime, m.rowid";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(rusqlite::params![from.to_string(), to.to_string()], |r| {
        Ok(CalendarTask {
            id: r.get(0)?,
            board_id: 0, // milestones have no board — the frontend never uses it for them
            board_name: str_(r, 1)?, // category name stands in as the "home" label
            list_name: String::new(),
            name: str_(r, 2)?,
            has_color: false,
            color: None,
            done: bool_(r, 4)?,
            is_milestone: true,
            has_due_date: true,
            due_datetime: opt_str(r, 3)?,
            ..Default::default()
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>()
}

/// Appends the calendar scope clauses (board ids / tag ids / member ids — each
/// non-empty dimension AND-combined with the others) to `where_sql`, pushing
/// their id lists onto `params` in order. Shared by [`calendar_tasks`] and
/// [`recurring_occurrences`] so both queries honor identical filters.
fn append_scope_clauses(
    where_sql: &mut String,
    params: &mut Vec<Box<dyn crate::sql::ToSql>>,
    board_ids: &[i64],
    tag_ids: &[i64],
    member_ids: &[i64],
) {
    if !board_ids.is_empty() {
        where_sql.push_str(&format!(" AND b.id IN ({})", placeholders(params.len(), board_ids.len())));
        params.extend(board_ids.iter().map(|id| Box::new(*id) as Box<dyn crate::sql::ToSql>));
    }
    if !tag_ids.is_empty() {
        where_sql.push_str(&format!(
            " AND c.id IN (SELECT card_id FROM card_tag WHERE deleted = 0 AND tag_id IN ({}))",
            placeholders(params.len(), tag_ids.len())
        ));
        params.extend(tag_ids.iter().map(|id| Box::new(*id) as Box<dyn crate::sql::ToSql>));
    }
    if !member_ids.is_empty() {
        where_sql.push_str(&format!(
            " AND c.id IN (SELECT card_id FROM card_member WHERE member_id IN ({}))",
            placeholders(params.len(), member_ids.len())
        ));
        params.extend(member_ids.iter().map(|id| Box::new(*id) as Box<dyn crate::sql::ToSql>));
    }
}

/// One extra [`CalendarTask`] row per occurrence of every recurring card that
/// falls inside `[from, to)` (task 85). The anchor — due date when present,
/// else start date — supplies the recurrence base and each occurrence's
/// time-of-day. Generated rows carry only that anchored field plus
/// `is_occurrence = true`, so the frontend renders one read-only chip per
/// occurrence day; scope filters apply exactly as in [`calendar_tasks`].
fn recurring_occurrences(
    conn: &Connection,
    from: &str,
    to: &str,
    board_ids: &[i64],
    tag_ids: &[i64],
    member_ids: &[i64],
) -> Result<Vec<CalendarTask>, Error> {
    let (from_date, to_date) = match (parse_iso_datetime(from), parse_iso_datetime(to)) {
        (Some(f), Some(t)) => (f.date(), t.date()),
        // Unparseable bounds: return the plain rows rather than a wrong range.
        _ => return Ok(Vec::new()),
    };

    // Only cards whose anchor can still produce occurrences before `to` are
    // fetched; the end-date cutoff is applied in Rust (stored formats vary).
    let mut where_sql = String::from("WHERE c.deleted = 0 AND c.repeat = 1 AND ( (c.hasDueDate = 1 AND c.due_datetime IS NOT NULL AND c.due_datetime < ?1) OR (c.hasStartDate = 1 AND c.start_datetime IS NOT NULL AND c.start_datetime < ?1))");
    let mut params: Vec<Box<dyn crate::sql::ToSql>> = vec![Box::new(to.to_string())];
    append_scope_clauses(&mut where_sql, &mut params, board_ids, tag_ids, member_ids);

    let sql = format!("SELECT c.id, b.id, b.name, l.name, c.name, c.hasColor, c.color, c.done, c.hasStartDate, c.start_datetime, c.hasDueDate, c.due_datetime, c.repeat_interval, c.repeat_unit, c.repeat_day_of_week, c.repeat_ordinal_in_month, c.repeat_month_of_year, c.repeat_endDateTime FROM card c JOIN list l ON l.id = c.list_id AND l.deleted = 0 JOIN board b ON b.id = l.board_id AND b.deleted = 0 {where_sql} ORDER BY c.rowid");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(crate::sql::params_from_iter(params), |r| {
        Ok((
            CalendarTask {
                id: r.get(0)?,
                board_id: int_(r, 1)?,
                board_name: str_(r, 2)?,
                list_name: str_(r, 3)?,
                name: str_(r, 4)?,
                has_color: bool_(r, 5)?,
                color: opt_str(r, 6)?,
                done: bool_(r, 7)?,
                has_start_date: bool_(r, 8)?,
                start_datetime: opt_str(r, 9)?,
                has_due_date: bool_(r, 10)?,
                due_datetime: opt_str(r, 11)?,
                ..Default::default()
            },
            RecurrenceRule::new(
                int_(r, 12)?,
                opt_str(r, 13)?.as_deref(),
                int_(r, 14)?,
                int_(r, 15)?,
                int_(r, 16)?,
            ),
            opt_str(r, 17)?, // repeat_endDateTime
        ))
    })?;

    let mut out = Vec::new();
    for row in rows {
        let (base, rule, end_raw) = row?;
        // Anchor: due date when present, else start date.
        let anchor_iso = if base.has_due_date {
            base.due_datetime.clone()
        } else {
            base.start_datetime.clone()
        };
        let Some(anchor) = anchor_iso.as_deref().and_then(parse_iso_datetime) else {
            continue; // no usable anchor — nothing to expand from
        };
        let end = end_raw.as_deref().and_then(parse_iso_datetime).map(|dt| dt.date());
        for date in occurrence_dates(anchor, &rule, end, from_date, to_date) {
            let iso = iso_utc(date, &anchor.time());
            let mut t = CalendarTask {
                id: base.id,
                board_id: base.board_id,
                board_name: base.board_name.clone(),
                list_name: base.list_name.clone(),
                name: base.name.clone(),
                has_color: base.has_color,
                color: base.color.clone(),
                done: base.done,
                ..Default::default()
            };
            // Only the anchored field is set on occurrence rows — historical
            // timestamps (added/done/released) would draw spurious chips.
            if base.has_due_date {
                t.has_due_date = true;
                t.due_datetime = Some(iso);
            } else {
                t.has_start_date = true;
                t.start_datetime = Some(iso);
            }
            t.is_occurrence = true;
            out.push(t);
        }
    }
    Ok(out)
}

/// `?n` placeholders for a slice of `count` ids starting after `offset` params.
fn placeholders(offset: usize, count: usize) -> String {
    (1..=count).map(|i| format!("?{}", offset + i)).collect::<Vec<_>>().join(", ")
}

/// One card's recurrence rule, normalized: interval clamped to >= 1 and the
/// unit defaulted to "day" (the editor always stores day/week/month/year).
struct RecurrenceRule {
    interval: i64,
    unit: String,
    /// 0 = unset (the editor's summary line only shows a weekday when this is
    /// > 0); otherwise 1..=6 with 1=Monday..6=Saturday. Sunday has no stored
    /// value — 0 means "not set" in the C# original, so weekly rules without an
    /// explicit weekday fall back to the anchor's own weekday.
    day_of_week: i64,
    /// 0 = unset; otherwise used as an ordinal for month/year rules.
    ordinal_in_month: i64,
    /// 0 = unset; otherwise 1..=12 — the month a yearly rule falls in.
    month_of_year: i64,
}

impl RecurrenceRule {
    fn new(interval: i64, unit: Option<&str>, day_of_week: i64, ordinal_in_month: i64, month_of_year: i64) -> Self {
        let unit = match unit {
            Some(u) if !u.is_empty() => u.to_string(),
            _ => "day".to_string(),
        };
        RecurrenceRule { interval: interval.max(1), unit, day_of_week, ordinal_in_month, month_of_year }
    }
}

/// All occurrence dates of `rule` anchored at `anchor` that fall inside
/// `[from, to_excl)` and never past `end` (inclusive) when set. Occurrences are
/// strictly after the anchor date — the card's own row already renders there —
/// and generation is bounded by construction: every loop stops at the last
/// candidate day in range (plus a hard step cap for month/year rules).
fn occurrence_dates(
    anchor: NaiveDateTime,
    rule: &RecurrenceRule,
    end: Option<NaiveDate>,
    from: NaiveDate,
    to_excl: NaiveDate,
) -> Vec<NaiveDate> {
    let last = match end {
        Some(e) => e.min(to_excl - TimeDelta::days(1)),
        None => to_excl - TimeDelta::days(1),
    };
    if last < from {
        return Vec::new();
    }
    let anchor_date = anchor.date();
    if anchor_date > last {
        return Vec::new();
    }

    let step = rule.interval.max(1);
    let mut out = Vec::new();
    match rule.unit.as_str() {
        "week" => {
            // With a weekday set, occurrences land on that weekday of every Nth
            // week from the anchor; otherwise the anchor's own weekday.
            let base = if (1..=6).contains(&rule.day_of_week) {
                first_day_on_or_after(anchor_date, rule.day_of_week)
            } else {
                anchor_date
            };
            for d in arithmetic_dates(base, 7 * step, from, last) {
                if d > anchor_date { out.push(d); }
            }
        }
        "month" => {
            // Every Nth month: the anchor's day-of-month clamped to the target
            // month's length — or the ordinal weekday / day when set.
            let mut k = 0i64;
            while k <= MAX_OCCURRENCE_STEPS {
                let Some(month_date) = add_months(anchor_date, step * k) else { break };
                if month_date > last { break }
                let d = if (1..=6).contains(&rule.day_of_week) && rule.ordinal_in_month >= 1 {
                    nth_weekday_of_month(month_date.year(), month_date.month(), rule.day_of_week, rule.ordinal_in_month)
                } else if rule.ordinal_in_month >= 1 {
                    // Ordinal alone reads as a day-of-month (clamped).
                    let day = rule.ordinal_in_month.min(days_in_month(month_date.year() as i64, month_date.month()) as i64).max(1);
                    NaiveDate::from_ymd_opt(month_date.year(), month_date.month(), day as u32)
                } else {
                    Some(clamp_day_to_month(month_date, anchor_date.day()))
                };
                if let Some(d) = d.filter(|&d| d > anchor_date && d >= from) { out.push(d); }
                k += 1;
            }
        }
        "year" => {
            // Every Nth year: the anchor's month/day (Feb 29 clamps to Feb 28),
            // or in a fixed month of the year when `month_of_year` is set.
            let mut k = 0i64;
            while k <= MAX_OCCURRENCE_STEPS {
                let Some(year_date) = add_years(anchor_date, step * k) else { break };
                if year_date > last { break }
                let d = if (1..=12).contains(&rule.month_of_year) {
                    let day = anchor_date.day().min(days_in_month(year_date.year() as i64, rule.month_of_year as u32));
                    NaiveDate::from_ymd_opt(year_date.year(), rule.month_of_year as u32, day)
                } else {
                    Some(year_date)
                };
                if let Some(d) = d.filter(|&d| d > anchor_date && d >= from) { out.push(d); }
                k += 1;
            }
        }
        // "day" and anything unrecognized: plain N-day stepping.
        _ => {
            for d in arithmetic_dates(anchor_date, step, from, last) {
                if d > anchor_date { out.push(d); }
            }
        }
    }
    out
}

/// Hard cap on month/year rule iterations (~833 years of monthly steps) — a
/// safety net so malformed data can never spin the generator.
const MAX_OCCURRENCE_STEPS: i64 = 10_000;

/// Dates `base + k*step_days` (k >= 0) that fall inside `[from, last]`,
/// fast-forwarded so the loop only visits candidates in range.
fn arithmetic_dates(base: NaiveDate, step_days: i64, from: NaiveDate, last: NaiveDate) -> Vec<NaiveDate> {
    let mut out = Vec::new();
    if base > last || step_days <= 0 {
        return out;
    }
    // First k with base + k*step >= from (delta may be negative).
    let delta = (from - base).num_days();
    let k_min = if delta <= 0 { 0 } else { (delta + step_days - 1) / step_days };
    let mut d = base + TimeDelta::days(k_min * step_days);
    while d <= last {
        out.push(d);
        d += TimeDelta::days(step_days);
    }
    out
}

/// First date on or after `d` whose weekday matches `day_of_week` (0=Sunday..6=Saturday).
fn first_day_on_or_after(d: NaiveDate, day_of_week: i64) -> NaiveDate {
    let target = monday_based(day_of_week);
    let offset = (target - d.weekday().num_days_from_monday() as i64 + 7) % 7;
    d + TimeDelta::days(offset)
}

/// Our weekday numbering (0=Sunday..6=Saturday) → chrono's Monday-based index.
fn monday_based(day_of_week: i64) -> i64 {
    (day_of_week + 6) % 7
}

/// The `ordinal`-th occurrence of `day_of_week` inside one month, or None when
/// that weekday does not appear often enough (e.g. a fifth Monday).
fn nth_weekday_of_month(year: i32, month: u32, day_of_week: i64, ordinal: i64) -> Option<NaiveDate> {
    if ordinal < 1 || !(1..=12).contains(&month) {
        return None;
    }
    let target = monday_based(day_of_week);
    let mut seen = 0i64;
    for day in 1..=days_in_month(year as i64, month) {
        let d = NaiveDate::from_ymd_opt(year, month, day)?;
        if d.weekday().num_days_from_monday() as i64 == target {
            seen += 1;
            if seen == ordinal {
                return Some(d);
            }
        }
    }
    None
}

/// Days in one calendar month (leap-year aware).
fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        _ => 28,
    }
}

fn is_leap_year(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// `d` shifted by whole months, clamping the day to the target month's length.
fn add_months(d: NaiveDate, months: i64) -> Option<NaiveDate> {
    let total = d.year() as i64 * 12 + (d.month() - 1) as i64 + months;
    // ±~29 million years — far beyond any real range, guards the date build.
    if !(-350_000_000..=350_000_000).contains(&total) {
        return None;
    }
    let year = total.div_euclid(12);
    let month = (total.rem_euclid(12) + 1) as u32;
    if !(i32::MIN as i64..=i32::MAX as i64).contains(&year) {
        return None;
    }
    Some(clamp_day_to_month(NaiveDate::from_ymd_opt(year as i32, month, 1)?, d.day()))
}

/// `d` shifted by whole years (Feb 29 clamps to Feb 28 on non-leap targets).
fn add_years(d: NaiveDate, years: i64) -> Option<NaiveDate> {
    let year = d.year() as i64 + years;
    if !(i32::MIN as i64..=i32::MAX as i64).contains(&year) {
        return None;
    }
    let day = if d.month() == 2 && d.day() == 29 && !is_leap_year(year) { 28 } else { d.day() };
    NaiveDate::from_ymd_opt(year as i32, d.month(), day)
}

/// `day` of the month containing `any_day_in_month`, clamped to its length.
fn clamp_day_to_month(any_day_in_month: NaiveDate, day: u32) -> NaiveDate {
    let day = day.min(days_in_month(any_day_in_month.year() as i64, any_day_in_month.month()));
    NaiveDate::from_ymd_opt(any_day_in_month.year(), any_day_in_month.month(), day).unwrap_or(any_day_in_month)
}

/// Parse a stored Taskitty datetime (JS `toISOString()` → RFC-3339 UTC), with a
/// bare-date fallback for defensively handling hand-edited rows.
fn parse_iso_datetime(s: &str) -> Option<NaiveDateTime> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.naive_utc());
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0))
}

/// Format a date with the anchor's time-of-day as Taskitty UTC ISO (millisecond precision).
fn iso_utc(date: NaiveDate, time: &chrono::NaiveTime) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        date.year(), date.month(), date.day(),
        time.hour(), time.minute(), time.second(), time.nanosecond() / 1_000_000
    )
}

/// Every non-deleted tag in the workspace (all boards), for calendar scope
/// filters — tags are per-board, so a board-scoped query can't feed them.
pub fn list_all_tags(conn: &Connection) -> Result<Vec<Tag>, Error> {
    let mut stmt = conn.prepare(
        "SELECT id,trelloTagId,board_id,name,color,useEstimatedCompletionDuration,\
         minEstimatedCompletionTimeUnit,minEstimatedCompletionTime,maxEstimatedCompletionTimeUnit,maxEstimatedCompletionTime \
         FROM tag WHERE deleted = 0 ORDER BY rowid",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Tag {
            id: r.get(0)?,
            trello_tag_id: opt_str(r, 1)?,
            board_id: int_(r, 2)?,
            name: str_(r, 3)?,
            color: opt_str(r, 4)?,
            use_estimated_completion_duration: bool_(r, 5)?,
            min_estimated_completion_time_unit: opt_str(r, 6)?,
            min_estimated_completion_time: f64_(r, 7)?,
            max_estimated_completion_time_unit: opt_str(r, 8)?,
            max_estimated_completion_time: f64_(r, 9)?,
            ..Default::default()
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>()
}

// ---------------------------------------------------------------------------
// Progress report / changelog / roadmap (Unity: UR_TkProgressReporterViewPanel)
// ---------------------------------------------------------------------------

/// Every non-deleted card with its board/list names and tags — the inputs for
/// report generation. Generation itself happens in the frontend, matching how
/// Unity builds `UR_TkProgressReport` from workspace data.
pub fn get_report_tasks(conn: &Connection) -> Result<Vec<ReportTask>, Error> {
    let sql = "SELECT c.id, b.id, b.name, l.name, c.name, c.description, c.hidden, l.hidden, \
                c.done, c.released, c.added_datetime, c.doneInVersion, \
                c.releasedInVersion, c.done_datetime, c.released_datetime, \
                c.coverAttachmentId \
               FROM card c \
               JOIN list l ON l.id = c.list_id AND l.deleted = 0 \
               JOIN board b ON b.id = l.board_id AND b.deleted = 0 \
               WHERE c.deleted = 0 ORDER BY c.rowid";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| {
        Ok(ReportTask {
            id: r.get(0)?,
            board_id: int_(r, 1)?,
            board_name: str_(r, 2)?,
            list_name: str_(r, 3)?,
            name: str_(r, 4)?,
            description: opt_str(r, 5)?,
            hidden: bool_(r, 6)?,
            list_hidden: bool_(r, 7)?,
            done: bool_(r, 8)?,
            released: bool_(r, 9)?,
            added_datetime: opt_str(r, 10)?,
            done_in_version: opt_str(r, 11)?,
            released_in_version: opt_str(r, 12)?,
            done_datetime: opt_str(r, 13)?,
            released_datetime: opt_str(r, 14)?,
            done_message: None, // filled below
            cover_attachment_id: opt_int(r, 15)?,
            tags: Vec::new(), // filled below
            milestones: Vec::new(), // filled below
        })
    })?;
    let mut tasks = rows.collect::<Result<Vec<_>, _>>()?;

    let tag_sql = "SELECT ct.card_id, t.name \
                   FROM card_tag ct JOIN tag t ON t.id = ct.tag_id \
                   WHERE ct.deleted = 0 AND t.deleted = 0 ORDER BY t.rowid";
    let mut tag_stmt = conn.prepare(tag_sql)?;
    let tag_rows: Vec<(i64, String)> = {
        let rows = tag_stmt.query_map([], |r| Ok((int_(r, 0)?, str_(r, 1)?)))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    // A report can contain thousands of cards. Looking up each tag/milestone
    // with `iter_mut().find()` made report loading O(cards × links), which was
    // noticeably slow before the frontend could start virtualizing its rows.
    let task_index: std::collections::HashMap<i64, usize> = tasks
        .iter()
        .enumerate()
        .map(|(index, task)| (task.id, index))
        .collect();
    for (card_id, name) in tag_rows {
        if let Some(&index) = task_index.get(&card_id) {
            tasks[index].tags.push(Tag { name, ..Default::default() });
        }
    }

    fill_done_messages(conn, &mut tasks, &task_index)?;

    // Milestone links (`card_milestone`); milestones are hard-deleted, so no
    // soft-delete filter is needed. Id + name only — the report filters by id.
    let ms_sql = "SELECT cm.card_id, m.id, m.name \
                  FROM card_milestone cm JOIN milestone m ON m.id = cm.milestone_id \
                  ORDER BY m.rowid";
    let mut ms_stmt = conn.prepare(ms_sql)?;
    let ms_rows: Vec<(i64, i64, String)> = {
        let rows = ms_stmt.query_map([], |r| Ok((int_(r, 0)?, int_(r, 1)?, str_(r, 2)?)))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for (card_id, id, name) in ms_rows {
        if let Some(&index) = task_index.get(&card_id) {
            tasks[index]
                .milestones
                .push(Milestone { id, name, ..Default::default() });
        }
    }

    Ok(tasks)
}

/// Sets each done card's completion note: its latest comment written at or
/// after the card was done, else its latest comment overall.
///
/// One pass over the comment table. This used to be two correlated subqueries
/// per card; `comment.card_id` has no index in the Unity-compatible schema, so
/// each one scanned every comment and a 3,500-card workspace took about 24
/// seconds to open its report.
fn fill_done_messages(
    conn: &Connection,
    tasks: &mut [ReportTask],
    task_index: &std::collections::HashMap<i64, usize>,
) -> Result<(), Error> {
    // "Latest" means highest (added_datetime, id); a missing date sorts first,
    // as NULL does in SQLite's descending order.
    type CommentKey = (Option<String>, i64);
    struct Latest {
        key: CommentKey,
        message: Option<String>,
    }
    fn keep_latest(slot: &mut Option<Latest>, key: &CommentKey, message: &Option<String>) {
        if slot.as_ref().is_none_or(|current| *key > current.key) {
            *slot = Some(Latest { key: key.clone(), message: message.clone() });
        }
    }

    let mut after_done: Vec<Option<Latest>> = Vec::new();
    let mut overall: Vec<Option<Latest>> = Vec::new();
    after_done.resize_with(tasks.len(), || None);
    overall.resize_with(tasks.len(), || None);

    let mut stmt = conn.prepare("SELECT card_id, added_datetime, id, message FROM comment")?;
    let comments = stmt.query_map([], |row| Ok((int_(row, 0)?, opt_str(row, 1)?, int_(row, 2)?, opt_str(row, 3)?)))?;
    for comment in comments {
        let (card_id, added, id, message) = comment?;
        let Some(&index) = task_index.get(&card_id) else { continue };
        let Some(done_at) = tasks[index].done_datetime.as_deref() else { continue };
        let key: CommentKey = (added, id);
        if key.0.as_deref().is_some_and(|added| added >= done_at) {
            keep_latest(&mut after_done[index], &key, &message);
        }
        keep_latest(&mut overall[index], &key, &message);
    }
    for (index, task) in tasks.iter_mut().enumerate() {
        let after = after_done[index].take().and_then(|latest| latest.message);
        task.done_message = after.or_else(|| overall[index].take().and_then(|latest| latest.message));
    }
    Ok(())
}

/// Workspace-wide, forecast-oriented task snapshot for Project Outlook.
/// Deliberately avoids full card detail loading: Outlook only needs status,
/// location, creation date, and duration-bearing tags.
pub fn get_outlook_tasks(conn: &Connection) -> Result<Vec<OutlookTask>, Error> {
    let mut tasks: Vec<OutlookTask> = {
        let mut st = conn.prepare(
            "SELECT c.id,b.id,b.name,l.id,l.name,c.name,c.hidden,l.hidden,c.done,c.doing,c.onhold,c.added_datetime \
             FROM card c JOIN list l ON l.id = c.list_id JOIN board b ON b.id = l.board_id \
             WHERE c.deleted = 0 AND l.deleted = 0 AND b.deleted = 0 ORDER BY b.position,b.rowid,l.position,c.position,c.rowid"
        )?;
        let rows = st.query_map([], |r| Ok(OutlookTask {
            id: int_(r, 0)?, board_id: int_(r, 1)?, board_name: str_(r, 2)?,
            list_id: int_(r, 3)?, list_name: str_(r, 4)?, name: str_(r, 5)?,
            hidden: bool_(r, 6)?, list_hidden: bool_(r, 7)?, done: bool_(r, 8)?,
            doing: bool_(r, 9)?, on_hold: bool_(r, 10)?, added_datetime: str_(r, 11)?,
            ..Default::default()
        }))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    if tasks.is_empty() { return Ok(tasks); }
    let mut tags_by_card: HashMap<i64, Vec<Tag>> = HashMap::new();
    let mut st = conn.prepare(
        "SELECT ct.card_id,t.id,t.trelloTagId,t.board_id,t.name,t.color,t.useEstimatedCompletionDuration,\
         t.minEstimatedCompletionTimeUnit,t.minEstimatedCompletionTime,t.maxEstimatedCompletionTimeUnit,t.maxEstimatedCompletionTime \
         FROM card_tag ct JOIN tag t ON t.id = ct.tag_id WHERE ct.deleted = 0 AND t.deleted = 0 ORDER BY ct.id"
    )?;
    let rows = st.query_map([], |r| Ok((int_(r, 0)?, Tag {
        id: int_(r, 1)?, trello_tag_id: opt_str(r, 2)?, board_id: int_(r, 3)?, name: str_(r, 4)?, color: opt_str(r, 5)?,
        use_estimated_completion_duration: bool_(r, 6)?, min_estimated_completion_time_unit: opt_str(r, 7)?, min_estimated_completion_time: f64_(r, 8)?,
        max_estimated_completion_time_unit: opt_str(r, 9)?, max_estimated_completion_time: f64_(r, 10)?, ..Default::default()
    })))?;
    for row in rows { let (card_id, tag) = row?; tags_by_card.entry(card_id).or_default().push(tag); }
    for task in &mut tasks { task.tags = tags_by_card.remove(&task.id).unwrap_or_default(); }
    // Card member names drive the per-assignee workload breakdown. One dynamic
    // IN query, mirroring attach_task_details; card_member has no soft delete.
    let mut members_by_card: HashMap<i64, Vec<String>> = HashMap::new();
    {
        let placeholders = (1..=tasks.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(",");
        let ids: Vec<i64> = tasks.iter().map(|t| t.id).collect();
        let args = crate::sql::params_from_iter(ids.iter().copied());
        let mut st = conn.prepare(&format!(
            "SELECT cm.card_id, mem.name \
             FROM card_member cm JOIN member mem ON mem.id = cm.member_id \
             WHERE cm.card_id IN ({placeholders}) ORDER BY mem.rowid"
        ))?;
        let rows = st.query_map(args, |r| Ok((int_(r, 0)?, str_(r, 1)?)))?;
        for row in rows { let (card_id, name) = row?; members_by_card.entry(card_id).or_default().push(name); }
    }
    for task in &mut tasks { task.members = members_by_card.remove(&task.id).unwrap_or_default(); }
    Ok(tasks)
}

// ---------------------------------------------------------------------------
// Attachments
// ---------------------------------------------------------------------------

/// All attachments linked to card `task_id` (`card_attachment` join), with the
/// full `file` BLOB so the UI can render image previews as data URLs. A card
/// may carry several attachments (card 122); rows come back in attachment
/// insertion order (`a.rowid`).
pub fn card_attachments(conn: &Connection, task_id: i64) -> Result<Vec<Attachment>, Error> {
    let sql = "SELECT a.id, a.name, a.description, a.file, a.isGif, a.width, a.height, \
               a.filePath, a.isAbsolutePath, a.assetGUID, a.link, a.addedDateTime \
               FROM attachment AS a JOIN card_attachment AS ca ON ca.attachment_id = a.id \
               WHERE ca.card_id = ? ORDER BY a.rowid";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![task_id], |r| {
        Ok(Attachment {
            id: int_(r, 0)?,
            name: str_(r, 1)?,
            description: opt_str(r, 2)?,
            file: r.get::<_, Option<Vec<u8>>>(3)?,
            is_gif: bool_(r, 4)?,
            width: int_(r, 5)?,
            height: int_(r, 6)?,
            file_path: str_(r, 7)?,
            is_absolute_path: bool_(r, 8)?,
            asset_guid: str_(r, 9)?,
            link: opt_str(r, 10)?,
            added_datetime: str_(r, 11)?,
            ..Default::default()
        })
    })?;
    let mut attachments: Vec<Attachment> = rows.collect::<Result<_, _>>()?;
    for attachment in &mut attachments {
        attachment.file = crate::attachment_store::read(conn, attachment.file.take(), &attachment.file_path)?;
    }
    Ok(attachments)
}

/// Guesses the MIME type of stored bytes by magic number (the DDL has no MIME
/// column). Mirrors the frontend's `editor::image_data_url` so both sides agree
/// on what counts as a previewable image.
pub(crate) fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Workspace media library (card 71): attachment rows that are not linked to any
/// card, comment or note and whose stored bytes sniff as a known image format.
/// These are the reusable blog cover images; newest first.
pub fn media_library(conn: &Connection) -> Result<Vec<MediaItem>, Error> {
    let sql = "SELECT a.id, a.name, a.addedDateTime, length(a.file), a.file \
               FROM attachment AS a \
               WHERE a.file IS NOT NULL AND length(a.file) > 0 \
                 AND NOT EXISTS (SELECT 1 FROM card_attachment ca WHERE ca.attachment_id = a.id) \
                 AND NOT EXISTS (SELECT 1 FROM comment_attachment cma WHERE cma.attachment_id = a.id) \
                 AND NOT EXISTS (SELECT 1 FROM note_attachment na WHERE na.attachment_id = a.id) \
               ORDER BY a.rowid DESC";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![], |r| {
        Ok((int_(r, 0)?, str_(r, 1)?, str_(r, 2)?, int_(r, 3)?, r.get::<_, Vec<u8>>(4)?))
    })?;
    let mut items = Vec::new();
    for row in rows {
        let (id, name, added_datetime, size_bytes, file) = row?;
        if image_mime(&file).is_some() {
            items.push(MediaItem { id, name, added_datetime, size_bytes });
        }
    }
    Ok(items)
}

/// One media-library item's stored bytes (name + file), for previews and inline
/// publishing. `None` when the id is unknown or no longer part of the library
/// (linked elsewhere or not an image).
pub fn media_bytes(conn: &Connection, attachment_id: i64) -> Result<Option<(String, Vec<u8>)>, Error> {
    let sql = "SELECT a.name, a.file FROM attachment AS a \
               WHERE a.id = ? AND a.file IS NOT NULL AND length(a.file) > 0 \
                 AND NOT EXISTS (SELECT 1 FROM card_attachment ca WHERE ca.attachment_id = a.id) \
                 AND NOT EXISTS (SELECT 1 FROM comment_attachment cma WHERE cma.attachment_id = a.id) \
                 AND NOT EXISTS (SELECT 1 FROM note_attachment na WHERE na.attachment_id = a.id)";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![attachment_id], |r| {
        Ok((str_(r, 0)?, r.get::<_, Vec<u8>>(1)?))
    })?;
    for row in rows {
        let (name, file) = row?;
        if image_mime(&file).is_some() { return Ok(Some((name, file))); }
    }
    Ok(None)
}

/// All attachments linked to any comment on card `task_id` (`comment_attachment` join),
/// with the full `file` BLOB so the UI can render image previews as data URLs. Returns
/// `(comment_id, attachment)` pairs in attachment insertion order; one call covers every
/// row of the focused comments surface (BLOBs stay out of the board graph — same rule as
/// [`card_attachments`]).
pub fn task_comment_attachments(conn: &Connection, task_id: i64) -> Result<Vec<(i64, Attachment)>, Error> {
    let sql = "SELECT co.id, a.id, a.name, a.description, a.file, a.isGif, a.width, a.height, \
               a.filePath, a.isAbsolutePath, a.assetGUID, a.link, a.addedDateTime \
               FROM attachment AS a \
               JOIN comment_attachment AS ca ON ca.attachment_id = a.id \
               JOIN comment AS co ON co.id = ca.comment_id \
               WHERE co.card_id = ? ORDER BY a.rowid";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![task_id], |r| {
        Ok((int_(r, 0)?, Attachment {
            id: int_(r, 1)?,
            name: str_(r, 2)?,
            description: opt_str(r, 3)?,
            file: r.get::<_, Option<Vec<u8>>>(4)?,
            is_gif: bool_(r, 5)?,
            width: int_(r, 6)?,
            height: int_(r, 7)?,
            file_path: str_(r, 8)?,
            is_absolute_path: bool_(r, 9)?,
            asset_guid: str_(r, 10)?,
            link: opt_str(r, 11)?,
            added_datetime: str_(r, 12)?,
            ..Default::default()
        }))
    })?;
    let mut attachments: Vec<(i64, Attachment)> = rows.collect::<Result<_, _>>()?;
    for (_, attachment) in &mut attachments {
        attachment.file = crate::attachment_store::read(conn, attachment.file.take(), &attachment.file_path)?;
    }
    Ok(attachments)
}

pub fn card_cover(conn: &Connection, task_id: i64) -> Result<Option<Attachment>, Error> {
    let sql = "SELECT a.id, a.name, a.file, a.filePath FROM card c JOIN attachment a ON a.id = c.coverAttachmentId WHERE c.id = ? AND c.deleted = 0";
    let mut attachment = conn.query_row(sql, params![task_id], |r| Ok(Attachment { id: int_(r, 0)?, name: str_(r, 1)?, file: r.get(2)?, file_path: str_(r, 3)?, ..Default::default() })).optional()?;
    if let Some(attachment) = &mut attachment {
        attachment.file = crate::attachment_store::read(conn, attachment.file.take(), &attachment.file_path)?;
    }
    Ok(attachment)
}

// ---------------------------------------------------------------------------
// Recurrence expansion tests (task 85)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod recurrence_tests {
    use super::*;

    fn dt(y: i32, m: u32, d: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(9, 30, 0).unwrap()
    }

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    /// Run the generator and render dates as `YYYY-MM-DD` strings for asserting.
    fn got(anchor: NaiveDateTime, rule: &RecurrenceRule, end: Option<NaiveDate>, from: NaiveDate, to_excl: NaiveDate) -> Vec<String> {
        occurrence_dates(anchor, rule, end, from, to_excl).iter().map(|d| d.format("%Y-%m-%d").to_string()).collect()
    }

    #[test]
    fn daily_steps_within_range_and_skips_anchor_day() {
        // 2026-07-01 is a Wednesday.
        let rule = RecurrenceRule::new(2, Some("day"), 0, 0, 0);
        assert_eq!(got(dt(2026, 7, 1), &rule, None, day(2026, 7, 1), day(2026, 7, 9)), vec!["2026-07-03", "2026-07-05", "2026-07-07"]);
    }

    #[test]
    fn daily_respects_inclusive_end_date() {
        let rule = RecurrenceRule::new(1, Some("day"), 0, 0, 0);
        assert_eq!(got(dt(2026, 7, 1), &rule, Some(day(2026, 7, 4)), day(2026, 7, 1), day(2026, 8, 1)), vec!["2026-07-02", "2026-07-03", "2026-07-04"]);
    }

    #[test]
    fn end_date_before_range_yields_nothing() {
        let rule = RecurrenceRule::new(1, Some("day"), 0, 0, 0);
        assert!(got(dt(2026, 7, 1), &rule, Some(day(2026, 6, 30)), day(2026, 7, 1), day(2026, 8, 1)).is_empty());
    }

    #[test]
    fn weekly_repeats_on_anchor_weekday() {
        let rule = RecurrenceRule::new(1, Some("week"), 0, 0, 0);
        assert_eq!(got(dt(2026, 7, 1), &rule, None, day(2026, 7, 1), day(2026, 8, 1)), vec!["2026-07-08", "2026-07-15", "2026-07-22", "2026-07-29"]);
    }

    #[test]
    fn weekly_with_weekday_starts_on_that_weekday() {
        // Anchor Wed 2026-07-01, every week on Monday (dow=1): first Mon is Jul 6.
        let rule = RecurrenceRule::new(1, Some("week"), 1, 0, 0);
        assert_eq!(got(dt(2026, 7, 1), &rule, None, day(2026, 7, 1), day(2026, 8, 1)), vec!["2026-07-06", "2026-07-13", "2026-07-20", "2026-07-27"]);
    }

    #[test]
    fn monthly_clamps_day_to_month_length() {
        // Anchor 2026-01-31 → Feb 28 (non-leap), Mar 31, Apr 30.
        let rule = RecurrenceRule::new(1, Some("month"), 0, 0, 0);
        assert_eq!(got(dt(2026, 1, 31), &rule, None, day(2026, 1, 31), day(2026, 5, 1)), vec!["2026-02-28", "2026-03-31", "2026-04-30"]);
    }

    #[test]
    fn monthly_ordinal_weekday() {
        // Every month on the 2nd Monday: Jul 13, Aug 10, Sep 14 (2026).
        let rule = RecurrenceRule::new(1, Some("month"), 1, 2, 0);
        assert_eq!(got(dt(2026, 7, 1), &rule, None, day(2026, 7, 1), day(2026, 10, 1)), vec!["2026-07-13", "2026-08-10", "2026-09-14"]);
    }

    #[test]
    fn yearly_repeats_same_month_day() {
        let rule = RecurrenceRule::new(1, Some("year"), 0, 0, 0);
        assert_eq!(got(dt(2026, 3, 15), &rule, None, day(2026, 3, 15), day(2030, 1, 1)), vec!["2027-03-15", "2028-03-15", "2029-03-15"]);
    }

    #[test]
    fn yearly_feb_29_clamps_on_non_leap_years() {
        let rule = RecurrenceRule::new(1, Some("year"), 0, 0, 0);
        assert_eq!(got(dt(2024, 2, 29), &rule, None, day(2024, 2, 29), day(2028, 1, 1)), vec!["2025-02-28", "2026-02-28", "2027-02-28"]);
    }

    #[test]
    fn yearly_fixed_month_of_year() {
        // Anchor Mar 15, yearly in month 11 → Nov 15 each year.
        let rule = RecurrenceRule::new(1, Some("year"), 0, 0, 11);
        assert_eq!(got(dt(2026, 3, 15), &rule, None, day(2026, 3, 15), day(2029, 1, 1)), vec!["2026-11-15", "2027-11-15", "2028-11-15"]);
    }

    #[test]
    fn occurrences_before_from_are_excluded() {
        let rule = RecurrenceRule::new(1, Some("day"), 0, 0, 0);
        assert_eq!(got(dt(2026, 6, 1), &rule, None, day(2026, 7, 1), day(2026, 7, 4)), vec!["2026-07-01", "2026-07-02", "2026-07-03"]);
    }

    #[test]
    fn generation_is_bounded_for_long_ranges() {
        // Five years of monthly occurrences: Jan 2026..Dec 2030 minus the anchor month.
        let rule = RecurrenceRule::new(1, Some("month"), 0, 0, 0);
        assert_eq!(occurrence_dates(dt(2026, 1, 1), &rule, None, day(2026, 1, 1), day(2031, 1, 1)).len(), 59);
    }

    #[test]
    fn iso_utc_preserves_anchor_time() {
        assert_eq!(iso_utc(day(2026, 7, 3), &chrono::NaiveTime::from_hms_opt(9, 30, 5).unwrap()), "2026-07-03T09:30:05.000Z");
    }

    #[test]
    fn parse_iso_datetime_handles_rfc3339_and_bare_dates() {
        assert_eq!(parse_iso_datetime("2026-07-01T09:30:00.000Z").unwrap().date(), day(2026, 7, 1));
        assert_eq!(parse_iso_datetime("2026-07-01").unwrap().time(), chrono::NaiveTime::from_hms_opt(0, 0, 0).unwrap());
        assert!(parse_iso_datetime("garbage").is_none());
    }

    #[test]
    fn add_months_and_years_edge_cases() {
        assert_eq!(add_months(day(2026, 12, 31), 1), Some(day(2027, 1, 31)));
        assert_eq!(add_months(day(2024, 1, 31), 1), Some(day(2024, 2, 29))); // leap year
        assert_eq!(add_years(day(2024, 2, 29), 4), Some(day(2028, 2, 29)));
    }

    #[test]
    fn nth_weekday_of_month_missing_returns_none() {
        // May 2026 has only four Mondays (4, 11, 18, 25) → fifth is None.
        assert!(nth_weekday_of_month(2026, 5, 1, 5).is_none());
        assert_eq!(nth_weekday_of_month(2026, 7, 1, 2), Some(day(2026, 7, 13)));
    }
}
