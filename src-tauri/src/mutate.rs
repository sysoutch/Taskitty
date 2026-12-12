//! Write-side operations: the Rust port of the mutating methods that live in
//! Unity's `UR_TkWorkspace.cs` (AddBoard/AddList/AddTask/MoveCard/...), minus
//! undo/redo and Trello sync, which are not part of v0.1.

use crate::sql::{params, Connection, Error};

use crate::db::now_utc;

/// `SELECT COALESCE(MAX(position), -1) + 1` helper (empty scope => 0).
fn next_position(conn: &Connection, sql: &str, param: i64) -> Result<i64, Error> {
    let mut st = conn.prepare(sql)?;
    let v: Option<Option<i64>> = st.query_row(params![param], |r| r.get(0)).ok();
    Ok(v.flatten().unwrap_or(-1) + 1)
}

// --- Boards ------------------------------------------------------------------

/// Creates an empty board. Callers that need a list must add one explicitly.
pub fn create_board(conn: &Connection, name: &str, description: Option<&str>) -> Result<i64, Error> {
    conn.execute(
        "INSERT INTO board (name, description) VALUES (?1, ?2)",
        params![name, description],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn rename_board(conn: &Connection, board_id: i64, name: &str) -> Result<(), Error> {
    conn.execute("UPDATE board SET name = ? WHERE id = ?", params![name, board_id]).map(|_| ())
}

/// Stores the three Unity workflow routing rules. Each selected target must
/// belong to the board; accepting a foreign list would silently corrupt the
/// card move performed later when a state is toggled.
pub fn save_board_workflow_rules(
    conn: &Connection,
    board_id: i64,
    move_done: bool, done_list_id: i64,
    move_doing: bool, doing_list_id: i64,
    move_on_hold: bool, on_hold_list_id: i64,
) -> Result<(), Error> {
    for (enabled, list_id) in [(move_done, done_list_id), (move_doing, doing_list_id), (move_on_hold, on_hold_list_id)] {
        if enabled && conn.query_row("SELECT EXISTS(SELECT 1 FROM list WHERE id = ? AND board_id = ?)", params![list_id, board_id], |row| row.get::<_, bool>(0))? == false {
            return Err(Error::QueryReturnedNoRows);
        }
    }
    conn.execute(
        "UPDATE board SET moveCardOnMarkDone = ?, moveCardOnMarkDoneToListId = ?, \
            moveCardOnMarkDoing = ?, moveCardOnMarkDoingToListId = ?, \
            moveCardOnMarkOnHold = ?, moveCardOnMarkOnHoldToListId = ? WHERE id = ?",
        params![move_done, done_list_id, move_doing, doing_list_id, move_on_hold, on_hold_list_id, board_id],
    ).map(|_| ())
}

/// Toggles the per-board auto tag assignment option (card 121). The frontend
/// combines this with the workspace-level preference; both must be enabled for
/// suggested tags to be assigned when a task is saved.
pub fn set_board_auto_assign_tags(conn: &Connection, board_id: i64, enabled: bool) -> Result<(), Error> {
    conn.execute(
        "UPDATE board SET autoAssignSuggestedTags = ? WHERE id = ?",
        params![enabled, board_id],
    ).map(|_| ())
}

/// Toggles the per-board "color cards by first tag" option (card 191). When
/// enabled, cards without a custom color show an accent strip in their first
/// assigned tag's color.
pub fn set_board_color_cards_by_first_tag(conn: &Connection, board_id: i64, enabled: bool) -> Result<(), Error> {
    conn.execute(
        "UPDATE board SET colorCardsByFirstTag = ? WHERE id = ?",
        params![enabled, board_id],
    ).map(|_| ())
}

/// Hard delete; the DDL cascades remove everything below. (Unity soft-deletes
/// and supports undo; v0.1 keeps it simple.)
pub fn remove_board(conn: &Connection, board_id: i64) -> Result<(), Error> {
    conn.execute("DELETE FROM board WHERE id = ?", params![board_id]).map(|_| ())
}

// --- Notes -------------------------------------------------------------------

pub fn create_note(conn: &Connection, title: &str, content: Option<&str>) -> Result<i64, Error> {
    conn.execute("INSERT INTO note (title, content) VALUES (?, ?)", params![title, content])?;
    Ok(conn.last_insert_rowid())
}

pub fn save_note(conn: &Connection, id: i64, title: &str, content: Option<&str>) -> Result<(), Error> {
    conn.execute("UPDATE note SET title = ?, content = ? WHERE id = ?", params![title, content, id]).map(|_| ())
}

pub fn remove_note(conn: &Connection, id: i64) -> Result<(), Error> {
    conn.execute("DELETE FROM note WHERE id = ?", params![id]).map(|_| ())
}

// --- Mind map thoughts ---------------------------------------------------------

/// Creates a thought and returns its new row id (the UI seeds the demo content
/// through this path on first load of an empty map).
pub fn create_mindmap_thought(conn: &Connection, title: &str, body: Option<&str>, x: f64, y: f64) -> Result<i64, Error> {
    conn.execute("INSERT INTO mindmap_thought (title, body, x, y) VALUES (?, ?, ?, ?)", params![title, body, x, y])?;
    Ok(conn.last_insert_rowid())
}

pub fn save_mindmap_thought(conn: &Connection, id: i64, title: &str, body: Option<&str>, parent_id: Option<i64>, x: f64, y: f64) -> Result<(), Error> {
    if parent_id == Some(id) || parent_id.is_some_and(|parent| conn.query_row("SELECT EXISTS(SELECT 1 FROM mindmap_thought WHERE id = ?)", params![parent], |row| row.get::<_, bool>(0)).map(|exists| !exists).unwrap_or(true)) { return Err(Error::QueryReturnedNoRows); }
    conn.execute("UPDATE mindmap_thought SET title = ?, body = ?, parent_id = ?, x = ?, y = ? WHERE id = ?", params![title, body, parent_id, x, y, id]).map(|_| ())
}

pub fn remove_mindmap_thought(conn: &Connection, id: i64) -> Result<(), Error> {
    conn.execute("DELETE FROM mindmap_thought WHERE id = ?", params![id]).map(|_| ())
}

// --- Flow chart ------------------------------------------------------------------

/// Upserts the single flow chart document row (id 1) and returns its id. The
/// Flow chart view keeps exactly one document per workspace (card 64).
pub fn save_flow_chart(conn: &Connection, title: &str, document: Option<&str>) -> Result<i64, Error> {
    conn.execute(
        "INSERT INTO flow_chart (id, title, document) VALUES (1, ?, ?) \
         ON CONFLICT(id) DO UPDATE SET title = excluded.title, document = excluded.document",
        params![title, document],
    )?;
    Ok(1)
}

/// Bumps the workspace's stable MAJOR.MINOR.PATCH release version. A build stamp on it (0.11.0.20261208013000) is
/// dropped: the next build stamps its own.
pub fn bump_workspace_version(conn: &Connection, kind: &str) -> Result<String, Error> {
    let current: String = conn.query_row("SELECT value FROM workspace_setting WHERE key = 'version'", [], |row| row.get(0))?;
    if !is_release_version(&current) { return Err(Error::InvalidQuery); }
    let parts: Vec<u64> = current.split('.').take(3).map(str::parse).collect::<Result<_, _>>().map_err(|_| Error::InvalidQuery)?;
    let next = match kind {
        "major" => format!("{}.0.0", parts[0].checked_add(1).ok_or(Error::InvalidQuery)?),
        "feature" => format!("{}.{}.0", parts[0], parts[1].checked_add(1).ok_or(Error::InvalidQuery)?),
        "patch" => format!("{}.{}.{}", parts[0], parts[1], parts[2].checked_add(1).ok_or(Error::InvalidQuery)?),
        _ => return Err(Error::InvalidQuery),
    };
    conn.execute("UPDATE workspace_setting SET value = ? WHERE key = 'version'", params![next])?;
    Ok(next)
}

/// Whether `version` is a release version: MAJOR.MINOR.PATCH ("0.9.0"), optionally followed by the build's date and
/// time as a fourth part, yyyymmddHHMMss ("0.11.0.20261208013000"), as a project that stamps its builds names them.
pub fn is_release_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    let digits = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    (parts.len() == 3 || parts.len() == 4)
        && parts[..3].iter().all(|part| digits(part) && part.len() <= 9)
        && parts.get(3).map_or(true, |stamp| digits(stamp) && stamp.len() == 14)
}

/// Sets the workspace's release version outright (a project's own version, such as a game's 0.9.0), where
/// `bump_workspace_version` only steps it. Returns the stored version.
pub fn set_workspace_version(conn: &Connection, version: &str) -> Result<String, Error> {
    let version = version.trim();
    if !is_release_version(version) { return Err(Error::InvalidQuery); }
    conn.execute(
        "INSERT INTO workspace_setting (key, value) VALUES ('version', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![version],
    )?;
    Ok(version.to_string())
}

/// One task a release marked released.
pub struct ReleasedTask { pub id: i64, pub name: String, pub board_id: i64 }

/// Releases every done task that isn't released yet: stamps `released`, `released_datetime` and
/// `releasedInVersion`. Narrowed to one board and/or to given task ids when asked; deleted tasks are never
/// touched. `version` defaults to the workspace's version and `released_datetime` to now. With `dry_run` it only
/// reports which tasks it would release. Returns the version and datetime used, and the tasks.
pub fn release_done_tasks(
    conn: &mut Connection, board_id: Option<i64>, task_ids: Option<&[i64]>, version: Option<&str>,
    released_datetime: Option<&str>, dry_run: bool,
) -> Result<(String, String, Vec<ReleasedTask>), Error> {
    let version = match version.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) if is_release_version(v) => v.to_string(),
        Some(_) => return Err(Error::InvalidQuery),
        None => crate::query::workspace_version(conn)?,
    };
    let when = match released_datetime.map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) if d.len() >= 10 && d.as_bytes()[4] == b'-' && d.as_bytes()[7] == b'-' => d.to_string(),
        Some(_) => return Err(Error::InvalidQuery),
        None => now_utc(),
    };
    let mut sql = String::from(
        "SELECT c.id, c.name, l.board_id FROM card AS c JOIN list AS l ON l.id = c.list_id          WHERE c.deleted = 0 AND c.done = 1 AND c.released = 0",
    );
    let mut values: Vec<i64> = Vec::new();
    if let Some(board) = board_id { sql.push_str(" AND l.board_id = ?"); values.push(board); }
    if let Some(ids) = task_ids {
        if ids.is_empty() { return Ok((version, when, Vec::new())); }
        sql.push_str(&format!(" AND c.id IN ({})", vec!["?"; ids.len()].join(",")));
        values.extend_from_slice(ids);
    }
    sql.push_str(" ORDER BY c.done_datetime, c.id");
    let tasks: Vec<ReleasedTask> = {
        let mut statement = conn.prepare(&sql)?;
        let rows = statement.query_map(crate::sql::params_from_iter(values), |row| {
            let name: Option<String> = row.get(1)?;
            Ok(ReleasedTask { id: row.get(0)?, name: name.unwrap_or_default(), board_id: row.get(2)? })
        })?;
        rows.collect::<Result<_, _>>()?
    };
    if dry_run || tasks.is_empty() { return Ok((version, when, tasks)); }
    let now = now_utc();
    let tx = conn.transaction()?;
    for task in &tasks {
        tx.execute(
            "UPDATE card SET released = 1, released_datetime = ?, releasedInVersion = ?, last_activity_datetime = ? WHERE id = ?",
            params![when, version, now, task.id],
        )?;
    }
    tx.commit()?;
    Ok((version, when, tasks))
}

/// Stores the workspace description in the workspace-owned key/value table
/// (task 283). `value` is NOT NULL, so clearing writes an empty string; the
/// insert arm covers workspaces that never got the key.
pub fn set_workspace_description(conn: &Connection, description: &str) -> Result<(), Error> {
    conn.execute(
        "INSERT INTO workspace_setting (key, value) VALUES ('description', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![description],
    ).map(|_| ())
}

// --- Lists ---------------------------------------------------------------------

pub fn add_list(conn: &Connection, board_id: i64, name: &str) -> Result<i64, Error> {
    let pos = next_position(conn, "SELECT COALESCE(MAX(position), -1) FROM list WHERE board_id = ?", board_id)?;
    conn.execute(
        "INSERT INTO list (board_id, position, name) VALUES (?, ?, ?)",
        params![board_id, pos, name],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn rename_list(conn: &Connection, list_id: i64, name: &str) -> Result<(), Error> {
    conn.execute("UPDATE list SET name = ? WHERE id = ?", params![name, list_id]).map(|_| ())
}

/// Removes the column and (via FK cascade) its tasks.
pub fn remove_list(conn: &Connection, list_id: i64) -> Result<(), Error> {
    conn.execute("DELETE FROM list WHERE id = ?", params![list_id]).map(|_| ())
}

pub fn set_list_hidden(conn: &Connection, list_id: i64, hidden: bool) -> Result<(), Error> {
    conn.execute("UPDATE list SET hidden = ? WHERE id = ?", params![hidden, list_id]).map(|_| ())
}

/// Sets a list's custom top border color (`list.hasColor`/`color`, Unity-compatible).
/// The hex is stored as-is; when clearing, callers pass the last hex so it stays in the DB with hasColor off (same convention as card colors).
pub fn set_list_color(conn: &Connection, list_id: i64, has_color: bool, color: Option<&str>) -> Result<(), Error> {
    conn.execute("UPDATE list SET hasColor = ?, color = ? WHERE id = ?", params![has_color, color, list_id]).map(|_| ())
}

pub fn move_all_tasks(conn: &mut Connection, from_list_id: i64, to_list_id: i64) -> Result<usize, Error> {
    if from_list_id == to_list_id { return Ok(0); }
    let tx = conn.transaction()?;
    let from_board: i64 = tx.query_row("SELECT board_id FROM list WHERE id = ? AND deleted = 0", params![from_list_id], |r| r.get(0))?;
    let to_board: i64 = tx.query_row("SELECT board_id FROM list WHERE id = ? AND deleted = 0", params![to_list_id], |r| r.get(0))?;
    if from_board != to_board { return Err(Error::QueryReturnedNoRows); }
    let mut position: i64 = tx.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM card WHERE list_id = ? AND deleted = 0", params![to_list_id], |r| r.get(0))?;
    let ids: Vec<i64> = {
        let mut statement = tx.prepare("SELECT id FROM card WHERE list_id = ? AND deleted = 0 ORDER BY position, rowid")?;
        let ids = statement.query_map(params![from_list_id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        ids
    };
    for id in &ids { tx.execute("UPDATE card SET list_id = ?, position = ? WHERE id = ?", params![to_list_id, position, id])?; position += 1; }
    tx.commit()?;

    // Unity's MoveAllTasks also updates workflow statuses on the moved cards — apply
    // the same per-list rules as a single-card move (keyed on the destination list).
    for id in &ids { check_task_state_on_moving_to_list(conn, *id, from_list_id, to_list_id)?; }
    Ok(ids.len())
}

/// Moves a list within its board — insert before `before_list_id` (or append at
/// the end when `None`) and renumber positions densely, mirroring Unity's
/// `UR_TkWorkspace.UpdateListPositions`. No-ops on same-list / cross-board drops.
pub fn move_list(conn: &mut Connection, list_id: i64, before_list_id: Option<i64>) -> Result<(), Error> {
    let tx = conn.transaction()?;

    let board_id: i64 = tx
        .query_row("SELECT board_id FROM list WHERE id = ? AND deleted = 0", params![list_id], |r| r.get(0))
        .map_err(|_| Error::QueryReturnedNoRows)?;

    if let Some(before) = before_list_id {
        if before == list_id {
            tx.rollback()?;
            return Ok(());
        }
        let other_board: i64 = tx
            .query_row("SELECT board_id FROM list WHERE id = ? AND deleted = 0", params![before], |r| r.get(0))
            .unwrap_or(-1);
        if other_board != board_id {
            tx.rollback()?;
            return Ok(()); // dropping across boards is not a v0.1 feature
        }
    }

    let mut ids: Vec<i64> = {
        let mut st = tx.prepare("SELECT id FROM list WHERE board_id = ? AND deleted = 0 ORDER BY position, rowid")?;
        let rows = st.query_map(params![board_id], |r| r.get::<_, i64>(0))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    let from_pos = match ids.iter().position(|&x| x == list_id) {
        Some(p) => p,
        None => return Err(Error::QueryReturnedNoRows),
    };
    ids.remove(from_pos);
    let to_pos = match before_list_id {
        Some(before) => ids.iter().position(|&x| x == before).unwrap_or(ids.len()),
        None => ids.len(),
    };
    ids.insert(to_pos, list_id);

    for (pos, id) in ids.into_iter().enumerate() {
        tx.execute("UPDATE list SET position = ? WHERE id = ?", params![pos as i64, id])?;
    }

    tx.commit()?;
    Ok(())
}

/// Reorders sidebar boards: inserts `board_id` before `before_board_id` (or at
/// the end when `None`) and renumbers positions densely, mirroring [`move_list`]
/// for the board scope. No-ops on self-drops.
pub fn move_board(conn: &mut Connection, board_id: i64, before_board_id: Option<i64>) -> Result<(), Error> {
    let tx = conn.transaction()?;

    if let Some(before) = before_board_id {
        if before == board_id {
            tx.rollback()?;
            return Ok(());
        }
    }

    let mut ids: Vec<i64> = {
        let mut st = tx.prepare("SELECT id FROM board WHERE deleted = 0 ORDER BY position, rowid")?;
        let rows = st.query_map([], |r| r.get::<_, i64>(0))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    let from_pos = match ids.iter().position(|&x| x == board_id) {
        Some(p) => p,
        None => return Err(Error::QueryReturnedNoRows),
    };
    ids.remove(from_pos);
    let to_pos = match before_board_id {
        Some(before) => ids.iter().position(|&x| x == before).unwrap_or(ids.len()),
        None => ids.len(),
    };
    ids.insert(to_pos, board_id);

    for (pos, id) in ids.into_iter().enumerate() {
        tx.execute("UPDATE board SET position = ? WHERE id = ?", params![pos as i64, id])?;
    }

    tx.commit()?;
    Ok(())
}

/// Moves a whole list (and therefore its cards) to another board.  Lists are
/// owned by boards while cards are owned by lists, so cards deliberately keep
/// their `list_id`; both affected boards are renumbered densely afterwards.
pub fn move_list_to_board(conn: &mut Connection, list_id: i64, to_board_id: i64) -> Result<(), Error> {
    let tx = conn.transaction()?;
    let from_board_id: i64 = tx.query_row(
        "SELECT board_id FROM list WHERE id = ? AND deleted = 0",
        params![list_id],
        |r| r.get(0),
    )?;
    tx.query_row(
        "SELECT id FROM board WHERE id = ? AND deleted = 0",
        params![to_board_id],
        |r| r.get::<_, i64>(0),
    )?;
    if from_board_id == to_board_id {
        tx.rollback()?;
        return Ok(());
    }

    let list_ids = |board_id| -> Result<Vec<i64>, Error> {
        let mut statement = tx.prepare(
            "SELECT id FROM list WHERE board_id = ? AND deleted = 0 ORDER BY position, rowid",
        )?;
        let ids = statement
            .query_map(params![board_id], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    };
    let mut source_ids = list_ids(from_board_id)?;
    source_ids.retain(|id| *id != list_id);
    let target_position = list_ids(to_board_id)?.len() as i64;

    tx.execute(
        "UPDATE list SET board_id = ?, position = ? WHERE id = ?",
        params![to_board_id, target_position, list_id],
    )?;
    for (position, id) in source_ids.into_iter().enumerate() {
        tx.execute("UPDATE list SET position = ? WHERE id = ?", params![position as i64, id])?;
    }
    tx.commit()?;
    Ok(())
}

// --- Tasks -----------------------------------------------------------------------

/// Appends a new task to the end of `list_id`. Returns its id.
pub fn add_task(conn: &Connection, list_id: i64, name: &str) -> Result<i64, Error> {
    add_task_with_author(conn, list_id, name, None)
}

/// Creates a task with an explicit author (`card.author_id`); `None` leaves it unset.
pub fn add_task_with_author(conn: &Connection, list_id: i64, name: &str, author: Option<i64>) -> Result<i64, Error> {
    add_task_stamped(conn, list_id, name, author).map(|(id, _)| id)
}

/// Same insert as [`add_task_with_author`], additionally returning the `added_datetime`
/// that was written. `added_datetime` (with the matching `edited_datetime` and
/// `last_activity_datetime`) is always generated here from [`now_utc`]: no caller,
/// desktop editor or API payload supplies it, so handlers that report the stamp to
/// their clients use this variant instead of re-reading the row they just created.
pub fn add_task_stamped(
    conn: &Connection,
    list_id: i64,
    name: &str,
    author: Option<i64>,
) -> Result<(i64, String), Error> {
    let now = now_utc();
    let pos = next_position(conn, "SELECT COALESCE(MAX(position), -1) FROM card WHERE list_id = ?", list_id)?;
    conn.execute(
        "INSERT INTO card (list_id, position, name, author_id, added_datetime, edited_datetime, last_activity_datetime) \
         VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![list_id, pos, name, author, now, now, now],
    )?;
    Ok((conn.last_insert_rowid(), now))
}

/// Deletes the task and (via FK cascade) its checklists/comments/links.
pub fn delete_task(conn: &Connection, task_id: i64) -> Result<(), Error> {
    // The cascade drops its milestone links; the rest of a milestone may now be all done.
    let milestones = crate::milestone_sync::card_milestone_ids(conn, task_id)?;
    conn.execute("DELETE FROM card WHERE id = ?", params![task_id])?;
    for milestone_id in milestones {
        crate::milestone_sync::sync_milestone(conn, milestone_id, false)?;
    }
    Ok(())
}

/// Unity's Copy Task action: duplicates scalar card fields into the same list.
pub fn copy_task(conn: &Connection, task_id: i64) -> Result<i64, Error> {
    let (list_id, name, description): (i64, String, Option<String>) = conn.query_row("SELECT list_id,name,description FROM card WHERE id = ? AND deleted = 0", params![task_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    add_task(conn, list_id, &format!("{name} (copy)" )).and_then(|id| { conn.execute("UPDATE card SET description = ? WHERE id = ?", params![description, id])?; Ok(id) })
}

pub fn set_task_hidden(conn: &Connection, task_id: i64, hidden: bool) -> Result<(), Error> {
    conn.execute("UPDATE card SET hidden = ? WHERE id = ?", params![hidden, task_id]).map(|_| ())
}

/// Flips `done` and stamps/clears `done_datetime`. Returns the new state.
/// A card workflow flag (Unity's per-card done/doing/on-hold toggles).
#[derive(Clone, Copy, PartialEq)]
pub enum CardFlag {
    Done,
    Doing,
    OnHold,
}

impl CardFlag {
    /// `(card column, board rule column, board target-list column)`.
    fn columns(self) -> (&'static str, &'static str, &'static str) {
        match self {
            CardFlag::Done => ("done", "moveCardOnMarkDone", "moveCardOnMarkDoneToListId"),
            CardFlag::Doing => ("doing", "moveCardOnMarkDoing", "moveCardOnMarkDoingToListId"),
            CardFlag::OnHold => ("onhold", "moveCardOnMarkOnHold", "moveCardOnMarkOnHoldToListId"),
        }
    }
}

/// Flips one workflow flag of a card and returns the new value. When the flag
/// turns *on* and the board has an auto-move rule for it, the card is moved to
/// the end of that list (Unity: `MoveCardOnMark*` / `...ToListId`). Turning a
/// flag off never moves the card.
///
/// The flag change and the routed move run in one transaction: a move that
/// fails (a busy database, say) leaves the card exactly as it was, never done
/// but still sitting in Doing.
pub fn toggle_card_flag(conn: &mut Connection, task_id: i64, flag: CardFlag) -> Result<bool, Error> {
    let col = flag.columns().0;
    let tx = conn.transaction()?;
    let current: bool = tx.query_row(
        &format!("SELECT {col} FROM card WHERE id = ? AND deleted = 0"),
        params![task_id],
        |r| -> Result<i64, Error> { r.get(0) },
    )? != 0;
    let now = now_utc();
    if flag == CardFlag::Done {
        // Done additionally stamps `done_datetime` (existing behaviour).
        tx.execute(
            "UPDATE card SET done = ?, done_datetime = ?, last_activity_datetime = ? WHERE id = ?",
            params![(if current { 0 } else { 1 }) as i64, if current { None } else { Some(now.clone()) }, now, task_id],
        )?;
    } else {
        tx.execute(
            &format!("UPDATE card SET {col} = ?, last_activity_datetime = ? WHERE id = ?"),
            params![(if current { 0 } else { 1 }) as i64, now, task_id],
        )?;
    }

    let new_value = !current;
    if new_value {
        route_to_flag_target(&tx, task_id, flag)?;
    }
    // Done changed (directly or through Done-list routing): milestones follow.
    crate::milestone_sync::sync_card_milestones(&tx, task_id)?;
    tx.commit()?;
    Ok(new_value)
}

/// Board workflow routing for one flag (Unity: MoveCardOnMark*ToListId): when the
/// card's board has the rule on and the card is not in its target list yet, the
/// card goes to the end of that list, and the list's own status rules apply
/// ([`check_task_state_on_moving_to_list`]). Returns whether the card moved.
fn route_to_flag_target(conn: &Connection, task_id: i64, flag: CardFlag) -> Result<bool, Error> {
    let (_, rule_col, target_col) = flag.columns();
    let (rule_on, target_list, cur_list): (bool, i64, i64) = conn.query_row(
        &format!(
            "SELECT b.{rule_col}, b.{target_col}, c.list_id FROM card AS c \
             JOIN list AS l ON l.id = c.list_id JOIN board AS b ON b.id = l.board_id \
             WHERE c.id = ? AND c.deleted = 0"
        ),
        params![task_id],
        |r| -> Result<(bool, i64, i64), Error> { Ok((r.get::<_, i64>(0)? != 0, r.get(1)?, r.get(2)?)) },
    )?;
    if !rule_on || target_list <= 0 || target_list == cur_list {
        return Ok(false);
    }
    let from_list_id = move_task_rows(conn, task_id, target_list, None)?;
    check_task_state_on_moving_to_list(conn, task_id, from_list_id, target_list)?;
    Ok(true)
}

/// Sets one workflow flag to `on` (the API's "mark done / doing / on hold"), as
/// opposed to the desktop's toggle. Turning a flag on goes through
/// [`toggle_card_flag`], so board routing applies exactly as in the app. A card
/// that already has the flag is still routed when it sits outside the target
/// list, so a repeated "done" puts a done card that was left in Doing into
/// Done. Turning a flag off never moves the card. Returns whether the card
/// changed (flag or list).
pub fn set_card_flag(conn: &mut Connection, task_id: i64, flag: CardFlag, on: bool) -> Result<bool, Error> {
    let col = flag.columns().0;
    let current: bool = conn.query_row(
        &format!("SELECT {col} FROM card WHERE id = ? AND deleted = 0"),
        params![task_id],
        |r| -> Result<i64, Error> { r.get(0) },
    )? != 0;
    match (on, current) {
        (true, false) => toggle_card_flag(conn, task_id, flag).map(|_| true),
        (true, true) => {
            let tx = conn.transaction()?;
            let moved = route_to_flag_target(&tx, task_id, flag)?;
            tx.commit()?;
            Ok(moved)
        }
        (false, true) => {
            let now = now_utc();
            if flag == CardFlag::Done {
                conn.execute(
                    "UPDATE card SET done = 0, done_datetime = NULL, last_activity_datetime = ? WHERE id = ?",
                    params![now, task_id],
                )?;
                crate::milestone_sync::sync_card_milestones(conn, task_id)?;
            } else {
                conn.execute(
                    &format!("UPDATE card SET {col} = 0, last_activity_datetime = ? WHERE id = ?"),
                    params![now, task_id],
                )?;
            }
            Ok(true)
        }
        (false, false) => Ok(false),
    }
}

/// Where a follow-up task made from a card in `source_list_id` goes (todos from a
/// finishing reflection, "Follow-up:" cards). Normally that source list. When the
/// source list is one of its board's workflow routing targets (Done, Doing, On
/// hold), a new task there would look done, in progress or parked although nobody
/// has touched it, so it goes to the board's Normal Priority list instead (where
/// `taskitty_capture` puts new work), or Backlog when there is none. Without either,
/// the source list is kept.
pub fn follow_up_list_id(conn: &Connection, source_list_id: i64) -> Result<i64, Error> {
    let (board_id, targets): (i64, Vec<i64>) = conn.query_row(
        "SELECT b.id, b.moveCardOnMarkDone, b.moveCardOnMarkDoneToListId, \
                b.moveCardOnMarkDoing, b.moveCardOnMarkDoingToListId, \
                b.moveCardOnMarkOnHold, b.moveCardOnMarkOnHoldToListId \
         FROM list AS l JOIN board AS b ON b.id = l.board_id WHERE l.id = ?",
        params![source_list_id],
        |r| -> Result<(i64, Vec<i64>), Error> {
            let mut targets = vec![];
            for (rule, list) in [(1, 2), (3, 4), (5, 6)] {
                let (on, id): (i64, i64) = (r.get(rule)?, r.get(list)?);
                if on != 0 && id > 0 { targets.push(id); }
            }
            Ok((r.get(0)?, targets))
        },
    )?;
    if !targets.contains(&source_list_id) {
        return Ok(source_list_id);
    }
    let lists: Vec<(i64, String)> = {
        let mut st = conn.prepare("SELECT id, COALESCE(name, '') FROM list WHERE board_id = ? AND deleted = 0 ORDER BY position, id")?;
        let rows = st.query_map(params![board_id], |r| -> Result<(i64, String), Error> { Ok((r.get(0)?, r.get(1)?)) })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for prefix in ["normal", "backlog"] {
        if let Some((id, _)) = lists.iter().find(|(id, name)| !targets.contains(id) && name.trim().to_lowercase().starts_with(prefix)) {
            return Ok(*id);
        }
    }
    Ok(source_list_id)
}

/// Toggles `done` (stamps `done_datetime`). Returns the new state.
pub fn toggle_done(conn: &mut Connection, task_id: i64) -> Result<bool, Error> {
    toggle_card_flag(conn, task_id, CardFlag::Done)
}

/// Toggles `released` and stamps/clears `released_datetime`. Unity does not
/// define an auto-move rule for release, unlike done/doing/on-hold.
pub fn toggle_released(conn: &Connection, task_id: i64) -> Result<bool, Error> {
    let current: bool = conn.query_row(
        "SELECT released FROM card WHERE id = ? AND deleted = 0", params![task_id],
        |r| -> Result<i64, Error> { r.get(0) },
    )? != 0;
    let now = now_utc();
    conn.execute(
        "UPDATE card SET released = ?, released_datetime = ?, last_activity_datetime = ? WHERE id = ?",
        params![(if current { 0 } else { 1 }) as i64, if current { None } else { Some(now.clone()) }, now, task_id],
    )?;
    Ok(!current)
}

/// Moves a task to `to_list_id` at dense index `position` (None => end of
/// list). Both affected lists are renumbered afterwards, mirroring Unity's
/// `UpdateTaskPositions`.
pub fn move_task(conn: &mut Connection, task_id: i64, to_list_id: i64, position: Option<i64>) -> Result<(), Error> {
    let tx = conn.transaction()?;
    let from_list_id = move_task_rows(&tx, task_id, to_list_id, position)?;

    // Unity's CheckTaskStateOnMovingToList: a cross-list move also updates the card's
    // workflow status from the board's routing rules. Pure reordering (same list) never
    // touches status, mirroring Unity's early return in MoveTask. It runs in the same
    // transaction as the move, so the two land together or not at all.
    if from_list_id != to_list_id {
        check_task_state_on_moving_to_list(&tx, task_id, from_list_id, to_list_id)?;
    }
    tx.commit()
}

/// The row work of [`move_task`] (membership, dense positions, tags) without its
/// own transaction or status rules; the caller provides both. Returns the list
/// the card came from.
fn move_task_rows(tx: &Connection, task_id: i64, to_list_id: i64, position: Option<i64>) -> Result<i64, Error> {
    let from_list_id: i64 = tx.query_row(
        "SELECT list_id FROM card WHERE id = ? AND deleted = 0", params![task_id], |r| r.get(0),
    )?;

    if from_list_id != to_list_id || position.is_some() {
        // Change membership first (no-op when already in the target list).
        tx.execute(
            "UPDATE card SET list_id = ?, last_activity_datetime = ? WHERE id = ?",
            params![to_list_id, now_utc(), task_id],
        )?;

        let mut affected: Vec<i64> = vec![to_list_id];
        if from_list_id != to_list_id {
            affected.push(from_list_id);
        }
        for (i, list_id) in affected.iter().enumerate() {
            let is_target = i == 0;
            let mut ids: Vec<i64> = {
                let mut st = tx.prepare(
                    "SELECT id FROM card WHERE list_id = ? AND deleted = 0 ORDER BY position, rowid")?;
                let rows = st.query_map(params![list_id], |r| -> Result<i64, Error> { r.get(0) })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            if is_target {
                ids.retain(|&id| id != task_id);
                let idx = match position {
                    Some(p) => p.max(0).min(ids.len() as i64),
                    None => ids.len() as i64,
                } as usize;
                ids.insert(idx, task_id);
            }
            for (pos, id) in ids.into_iter().enumerate() {
                tx.execute("UPDATE card SET position = ? WHERE id = ?", params![pos as i64, id])?;
            }
        }

        // A move onto another board carries its tags along by name (Trello does
        // the same with labels); otherwise they would point at the old board.
        if from_list_id != to_list_id {
            let to_board: i64 = tx.query_row("SELECT board_id FROM list WHERE id = ?", params![to_list_id], |r| r.get(0))?;
            localize_card_tags(tx, task_id, to_board)?;
        }
    }
    Ok(from_list_id)
}

/// Port of Unity's `CheckTaskStateOnMovingToList` (UR_TkWorkspace.cs): moving a card
/// into a configured workflow target list also changes its status — into the Done
/// target it marks done (stamping `done_datetime`, clearing doing/on-hold), into the
/// Doing target it marks doing and clears on-hold, leaving the Doing target clears
/// doing, and into the On-Hold target it swaps doing for on-hold. Driven by the same
/// `moveCardOnMark*` board columns as the mark-to-move rules, so no schema change is
/// needed. A card already done keeps its done flag when routed to Doing (Unity leaves
/// it untouched too); Unity's hidden-flag bookkeeping has no equivalent here and is
/// intentionally omitted.
pub fn check_task_state_on_moving_to_list(conn: &Connection, task_id: i64, from_list_id: i64, to_list_id: i64) -> Result<(), Error> {
    let (mark_done, done_list, mark_doing, doing_list, mark_hold, hold_list): (bool, i64, bool, i64, bool, i64) = conn.query_row(
        "SELECT b.moveCardOnMarkDone, b.moveCardOnMarkDoneToListId, \
                b.moveCardOnMarkDoing, b.moveCardOnMarkDoingToListId, \
                b.moveCardOnMarkOnHold, b.moveCardOnMarkOnHoldToListId \
         FROM board AS b JOIN list AS l ON l.board_id = b.id WHERE l.id = ?",
        params![to_list_id],
        |r| Ok((
            r.get::<_, i64>(0)? != 0, r.get(1)?,
            r.get::<_, i64>(2)? != 0, r.get(3)?,
            r.get::<_, i64>(4)? != 0, r.get(5)?,
        )),
    )?;

    if mark_done && to_list_id == done_list {
        // Moving into the Done target list.
        let (is_done, is_doing, is_hold): (bool, bool, bool) = conn.query_row(
            "SELECT done, doing, onhold FROM card WHERE id = ? AND deleted = 0", params![task_id],
            |r| Ok((r.get::<_, i64>(0)? != 0, r.get::<_, i64>(1)? != 0, r.get::<_, i64>(2)? != 0)),
        )?;
        if !is_done {
            // MarkTaskAsDone: done + stamp, clears doing/on-hold (Unity's MarkTasksAsDone).
            let now = now_utc();
            conn.execute(
                "UPDATE card SET done = 1, done_datetime = ?, doing = 0, onhold = 0, last_activity_datetime = ? WHERE id = ?",
                params![now.clone(), now, task_id],
            )?;
            crate::milestone_sync::sync_card_milestones(conn, task_id)?;
        } else if is_doing || is_hold {
            conn.execute("UPDATE card SET doing = 0, onhold = 0 WHERE id = ?", params![task_id])?;
        }
    } else if mark_doing && to_list_id == doing_list {
        // Moving into the Doing target list: mark doing (unless already done — Unity
        // leaves a done card untouched) and clear on-hold.
        let (is_done, is_doing): (bool, bool) = conn.query_row(
            "SELECT done, doing FROM card WHERE id = ? AND deleted = 0", params![task_id],
            |r| Ok((r.get::<_, i64>(0)? != 0, r.get::<_, i64>(1)? != 0)),
        )?;
        if !is_doing && !is_done {
            conn.execute("UPDATE card SET doing = 1 WHERE id = ?", params![task_id])?;
        }
        conn.execute("UPDATE card SET onhold = 0 WHERE id = ?", params![task_id])?;
    } else {
        // Moving elsewhere: leaving the Doing target clears doing, and entering the
        // On-Hold target swaps doing for on-hold.
        if mark_doing && from_list_id == doing_list {
            conn.execute("UPDATE card SET doing = 0 WHERE id = ? AND doing = 1", params![task_id])?;
        }
        if mark_hold && to_list_id == hold_list {
            conn.execute("UPDATE card SET doing = 0, onhold = 1 WHERE id = ?", params![task_id])?;
        }
    }
    Ok(())
}

use taskitty_model::{Member, Tag};

use crate::query::{opt_str, str_};

/// Persists the scalar fields of a task. The UI sends back the full object it
/// loaded plus user edits; nested join data is ignored here on purpose.
pub fn save_task(conn: &Connection, t: &taskitty_model::Task) -> Result<(), Error> {
    save_task_if_current(conn, t, None).map(|_| ())
}

/// Persists scalar task fields only if the caller's edit timestamp still
/// matches the stored row. Desktop editors hold a snapshot while an MCP/API
/// client can change the same SQLite database, so an unconditional full-row
/// save would otherwise restore stale fields and silently lose that change.
/// `None` retains the server-side read-modify-write behavior used by API
/// handlers that have just loaded the authoritative row.
pub fn save_task_if_current(
    conn: &Connection,
    t: &taskitty_model::Task,
    expected_edited_datetime: Option<&str>,
) -> Result<bool, Error> {
    let now = now_utc();
    // Milestones follow a done change made through a full save (editor checkbox, API edit).
    let was_done: Option<bool> = conn
        .query_row("SELECT done FROM card WHERE id = ?", params![t.id], |r| r.get::<_, i64>(0))
        .map(|v| v != 0)
        .ok();
    let changed = conn.execute(
        "UPDATE card SET \
            name = ?, description = ?, hasColor = ?, color = ?, \
            hidden = ?, done = ?, doing = ?, onhold = ?, released = ?, \
            repeat = ?, repeat_interval = ?, repeat_unit = ?, \
            repeat_day_of_week = ?, repeat_ordinal_in_month = ?, repeat_month_of_year = ?, \
            repeat_endDateTime = ?, hasStartDate = ?, start_datetime = ?, hasDueDate = ?, due_datetime = ?, \
            useEstimatedCompletionDuration = ?, minEstimatedCompletionTimeUnit = ?, minEstimatedCompletionTime = ?, \
            maxEstimatedCompletionTimeUnit = ?, maxEstimatedCompletionTime = ?, \
            doneInVersion = ?, releasedInVersion = ?, \
            edited_datetime = ?, last_activity_datetime = ? \
         WHERE id = ? AND (CAST(? AS TEXT) IS NULL OR edited_datetime = ?)",
        params![
            t.name, t.description, t.has_color as i64, t.color,
            t.hidden as i64, t.done as i64, t.doing as i64, t.on_hold as i64, t.released as i64,
            t.repeat as i64, t.repeat_interval, t.repeat_unit,
            t.repeat_day_of_week, t.repeat_ordinal_in_month, t.repeat_month_of_year,
            t.repeat_end_date_time, t.has_start_date as i64, t.start_datetime,
            t.has_due_date as i64, t.due_datetime,
            t.use_estimated_completion_duration as i64,
            t.min_estimated_completion_time_unit, t.min_estimated_completion_time,
            t.max_estimated_completion_time_unit, t.max_estimated_completion_time,
            t.done_in_version, t.released_in_version,
            now, now, t.id, expected_edited_datetime, expected_edited_datetime,
        ],
    )?;
    if changed == 1 && was_done.is_some_and(|before| before != t.done) {
        crate::milestone_sync::sync_card_milestones(conn, t.id)?;
    }
    Ok(changed == 1)
}

#[cfg(test)]
mod stale_save_tests {
    use super::*;
    use crate::sql::Connection;
    use taskitty_model::Task;

    #[test]
    fn conditional_save_refuses_a_stale_editor_snapshot() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(crate::schema::SCHEMA).unwrap();
        conn.execute(
            "INSERT INTO card (id, name, edited_datetime, last_activity_datetime) VALUES (1, 'MCP update', 'newer', 'newer')",
            [],
        )
        .unwrap();
        let stale = Task { id: 1, name: "desktop draft".into(), edited_datetime: "older".into(), ..Default::default() };

        assert!(!save_task_if_current(&conn, &stale, Some(&stale.edited_datetime)).unwrap());
        let name: String = conn.query_row("SELECT name FROM card WHERE id = 1", [], |row| row.get(0)).unwrap();
        assert_eq!(name, "MCP update");
    }
}

#[cfg(test)]
mod added_datetime_tests {
    use super::*;

    #[test]
    fn task_creation_stamps_added_datetime_without_caller_input() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(crate::schema::SCHEMA).unwrap();
        conn.execute("INSERT INTO board (name) VALUES ('board')", []).unwrap();
        conn.execute("INSERT INTO list (board_id, name) VALUES (1, 'list')", []).unwrap();

        // Nothing in the request supplies a date: the create path is the only place
        // `added_datetime` comes from, and it must match what the row actually holds.
        let (id, returned) = add_task_stamped(&conn, 1, "created through the api", None).unwrap();
        assert!(returned.ends_with("Z"));
        let stored: String = conn.query_row("SELECT added_datetime FROM card WHERE id = ?", params![id], |r| r.get(0)).unwrap();
        assert_eq!(stored, returned);
    }
}

#[cfg(test)]
mod workflow_routing_tests {
    use super::*;

    /// Board 1: Done (1), Doing (2), Normal Priority (3), On Hold (4), routing on.
    fn routed_board() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(crate::schema::SCHEMA).unwrap();
        conn.execute("INSERT INTO board (name) VALUES ('board')", []).unwrap();
        for (position, name) in ["Done", "Doing", "Normal Priority", "On Hold"].iter().enumerate() {
            conn.execute("INSERT INTO list (board_id, position, name) VALUES (1, ?, ?)", params![position as i64, *name]).unwrap();
        }
        save_board_workflow_rules(&conn, 1, true, 1, true, 2, true, 4).unwrap();
        conn
    }

    fn state(conn: &Connection, id: i64) -> (i64, bool, bool) {
        conn.query_row("SELECT list_id, done, doing FROM card WHERE id = ?", params![id],
            |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0, r.get::<_, i64>(2)? != 0))).unwrap()
    }

    /// A routed move that fails must not leave the flag behind: before, "done" was
    /// written first and a failed move left a done card in Doing for good, since a
    /// retry saw it already done and skipped the move.
    #[test]
    fn a_failed_routed_move_leaves_the_card_unchanged() {
        let mut conn = routed_board();
        let id = add_task(&conn, 2, "in progress").unwrap();
        conn.execute("UPDATE card SET doing = 1 WHERE id = ?", params![id]).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER block_move BEFORE UPDATE OF list_id ON card BEGIN SELECT RAISE(ABORT, 'busy'); END;",
        ).unwrap();
        assert!(set_card_flag(&mut conn, id, CardFlag::Done, true).is_err());
        assert_eq!(state(&conn, id), (2, false, true));

        conn.execute_batch("DROP TRIGGER block_move").unwrap();
        set_card_flag(&mut conn, id, CardFlag::Done, true).unwrap();
        assert_eq!(state(&conn, id), (1, true, false));
    }

    #[test]
    fn follow_ups_from_a_routing_target_go_to_normal_priority() {
        let conn = routed_board();
        assert_eq!(follow_up_list_id(&conn, 2).unwrap(), 3); // Doing -> Normal Priority
        assert_eq!(follow_up_list_id(&conn, 1).unwrap(), 3); // Done -> Normal Priority
        assert_eq!(follow_up_list_id(&conn, 3).unwrap(), 3); // a plain list keeps them
        save_board_workflow_rules(&conn, 1, false, 1, false, 2, false, 4).unwrap();
        assert_eq!(follow_up_list_id(&conn, 2).unwrap(), 2); // routing off: source list
    }
}

// --- Checklists / todos ---------------------------------------------------------

pub fn add_checklist(conn: &Connection, card_id: i64, name: &str) -> Result<i64, Error> {
    let pos = next_position(conn, "SELECT COALESCE(MAX(position), -1) FROM checklist WHERE card_id = ?", card_id)?;
    conn.execute(
        "INSERT INTO checklist (card_id, position, name) VALUES (?, ?, ?)",
        params![card_id, pos, name],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn rename_checklist(conn: &Connection, checklist_id: i64, name: &str) -> Result<(), Error> {
    conn.execute("UPDATE checklist SET name = ? WHERE id = ?", params![name, checklist_id]).map(|_| ())
}

/// Removes the checklist and (via FK cascade) its todos.
pub fn remove_checklist(conn: &Connection, checklist_id: i64) -> Result<(), Error> {
    conn.execute("DELETE FROM checklist WHERE id = ?", params![checklist_id]).map(|_| ())
}

pub fn remove_all_checklists(conn: &Connection, task_id: i64) -> Result<usize, Error> { conn.execute("DELETE FROM checklist WHERE card_id = ?", params![task_id]) }

pub fn add_todo(conn: &Connection, checklist_id: i64, name: &str) -> Result<i64, Error> {
    let pos = next_position(conn, "SELECT COALESCE(MAX(position), -1) FROM todo WHERE checklist_id = ?", checklist_id)?;
    conn.execute(
        "INSERT INTO todo (checklist_id, position, name, done) VALUES (?, ?, ?, 0)",
        params![checklist_id, pos, name],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn rename_todo(conn: &Connection, todo_id: i64, name: &str) -> Result<(), Error> {
    conn.execute("UPDATE todo SET name = ? WHERE id = ?", params![name, todo_id]).map(|_| ())
}

/// Flips `done`. Returns the new state.
pub fn toggle_todo(conn: &Connection, todo_id: i64) -> Result<bool, Error> {
    let current: bool = conn.query_row("SELECT done FROM todo WHERE id = ?", params![todo_id], |r| -> Result<i64, Error> { r.get(0) })
        .map(|b| b != 0).unwrap_or(false);
    conn.execute("UPDATE todo SET done = ? WHERE id = ?", params![(if current { 0 } else { 1 }) as i64, todo_id])?;
    Ok(!current)
}

pub fn remove_todo(conn: &Connection, todo_id: i64) -> Result<(), Error> {
    conn.execute("DELETE FROM todo WHERE id = ?", params![todo_id]).map(|_| ())
}

// --- Comments ---------------------------------------------------------------------

/// Adds a comment authored by the first member of the database (Unity uses the
/// currently selected user; v0.1 has no user switching yet). Returns id.
pub fn add_comment(conn: &Connection, card_id: i64, message: &str) -> Result<i64, Error> {
    add_comment_with_author(conn, card_id, message, None)
}

/// Adds a comment with an explicit author; `None` falls back to the first
/// member of the database. Returns id.
pub fn add_comment_with_author(conn: &Connection, card_id: i64, message: &str, author: Option<i64>) -> Result<i64, Error> {
    let author = match author {
        Some(id) => Some(id),
        None => conn
            .query_row("SELECT id FROM member ORDER BY rowid LIMIT 1", [], |r| r.get(0))
            .ok(),
    };
    let now = now_utc();
    conn.execute(
        "INSERT INTO comment (card_id, author_id, message, added_datetime, edited_datetime) \
         VALUES (?, ?, ?, ?, ?)",
        params![card_id, author, message, now, now],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Returns rows changed (0 when the comment does not exist), so API callers can 404.
pub fn delete_comment(conn: &Connection, comment_id: i64) -> Result<usize, Error> {
    conn.execute("DELETE FROM comment WHERE id = ?", params![comment_id])
}

/// Edits a comment's message and stamps `edited_datetime`. Returns rows changed.
pub fn edit_comment(conn: &Connection, comment_id: i64, message: &str) -> Result<usize, Error> {
    conn.execute(
        "UPDATE comment SET message = ?, edited_datetime = ? WHERE id = ?",
        params![message, now_utc(), comment_id],
    )
}

// --- Tags -----------------------------------------------------------------------------

/// Creates a board tag. `color` is a hex string (stored verbatim; the `tag`
/// table has no `hasColor` flag).
pub fn create_tag(conn: &Connection, board_id: i64, name: &str, color: Option<&str>) -> Result<i64, Error> {
    conn.execute(
        "INSERT INTO tag (board_id, name, color) VALUES (?, ?, ?)",
        params![board_id, name, color],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Updates a board tag, including the Unity estimated-completion fields used
/// by Project Outlook. The tag remains a board-owned shared definition.
pub fn save_tag(conn: &Connection, tag: &Tag) -> Result<(), Error> {
    conn.execute(
        "UPDATE tag SET name = ?, color = ?, useEstimatedCompletionDuration = ?, \
         minEstimatedCompletionTimeUnit = ?, minEstimatedCompletionTime = ?, \
         maxEstimatedCompletionTimeUnit = ?, maxEstimatedCompletionTime = ? WHERE id = ?",
        params![
            tag.name, tag.color, tag.use_estimated_completion_duration as i64,
            tag.min_estimated_completion_time_unit, tag.min_estimated_completion_time,
            tag.max_estimated_completion_time_unit, tag.max_estimated_completion_time, tag.id,
        ],
    )?;
    Ok(())
}

/// Removes the tag and (via FK cascade on `card_tag`) its links to cards.
pub fn remove_tag(conn: &Connection, tag_id: i64) -> Result<(), Error> {
    conn.execute("DELETE FROM tag WHERE id = ?", params![tag_id]).map(|_| ())
}

/// Links a card and a tag (no-ops when already linked). Tags are board-scoped
/// like Trello labels, so a tag from another board is resolved to the card's
/// board's same-named tag (created there when missing) — every read filters by
/// the card's board, and a foreign link would be stored but never shown.
/// Returns the tag id that was actually linked.
pub fn add_tag_to_card(conn: &Connection, card_id: i64, tag_id: i64) -> Result<i64, Error> {
    let board_id = card_board_id(conn, card_id)?;
    let tag_board: i64 = conn.query_row("SELECT board_id FROM tag WHERE id = ?", params![tag_id], |r| r.get(0))?;
    let tag_id = if tag_board == board_id {
        tag_id
    } else {
        crate::xworkspace::ensure_tag(conn, conn, board_id, tag_id)?
    };
    let existing: i64 = conn.query_row(
        "SELECT COUNT(*) FROM card_tag WHERE card_id = ? AND tag_id = ?", params![card_id, tag_id], |r| r.get(0),
    )?;
    if existing == 0 {
        conn.execute(
            "INSERT INTO card_tag (card_id, tag_id) VALUES (?, ?)", params![card_id, tag_id],
        )?;
    }
    Ok(tag_id)
}

fn card_board_id(conn: &Connection, card_id: i64) -> Result<i64, Error> {
    conn.query_row(
        "SELECT l.board_id FROM card AS c JOIN list AS l ON l.id = c.list_id WHERE c.id = ?",
        params![card_id], |r| r.get(0),
    )
}

/// Relinks every tag of `card_id` that belongs to another board onto the
/// same-named tag of `board_id` (created with the original color and
/// estimates when missing). Used when a card moves between boards and to
/// repair links written before tags were validated (task 86).
pub fn localize_card_tags(conn: &Connection, card_id: i64, board_id: i64) -> Result<(), Error> {
    let foreign: Vec<(i64, i64)> = {
        let mut st = conn.prepare(
            "SELECT ct.id, ct.tag_id FROM card_tag AS ct JOIN tag AS t ON t.id = ct.tag_id \
             WHERE ct.card_id = ? AND t.board_id IS NOT ? AND t.deleted = 0")?;
        let rows = st.query_map(params![card_id, board_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for (link_id, tag_id) in foreign {
        let local = crate::xworkspace::ensure_tag(conn, conn, board_id, tag_id)?;
        let already: i64 = conn.query_row(
            "SELECT COUNT(*) FROM card_tag WHERE card_id = ? AND tag_id = ?", params![card_id, local], |r| r.get(0),
        )?;
        if already > 0 {
            conn.execute("DELETE FROM card_tag WHERE id = ?", params![link_id])?;
        } else {
            conn.execute("UPDATE card_tag SET tag_id = ? WHERE id = ?", params![local, link_id])?;
        }
    }
    Ok(())
}

/// Workspace-open repair: localizes every card whose tag links point at
/// another board's tags. A cheap no-op query when the workspace is clean.
pub fn repair_cross_board_tags(conn: &Connection) -> Result<usize, Error> {
    let cards: Vec<(i64, i64)> = {
        let mut st = conn.prepare(
            "SELECT DISTINCT ct.card_id, l.board_id FROM card_tag AS ct \
             JOIN tag AS t ON t.id = ct.tag_id JOIN card AS c ON c.id = ct.card_id \
             JOIN list AS l ON l.id = c.list_id \
             WHERE t.board_id IS NOT l.board_id AND t.deleted = 0")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for &(card_id, board_id) in &cards {
        localize_card_tags(conn, card_id, board_id)?;
    }
    Ok(cards.len())
}

pub fn remove_tag_from_card(conn: &Connection, card_id: i64, tag_id: i64) -> Result<(), Error> {
    conn.execute("DELETE FROM card_tag WHERE card_id = ? AND tag_id = ?", params![card_id, tag_id]).map(|_| ())
}

pub fn remove_all_tags_from_card(conn: &Connection, card_id: i64) -> Result<usize, Error> { conn.execute("DELETE FROM card_tag WHERE card_id = ?", params![card_id]) }

// --- Members -----------------------------------------------------------------------------

/// All members including their Unity-compatible avatar BLOB. The editor uses
/// this only in the workspace member manager, where the small image payload is
/// necessary to preview and replace an avatar.
pub fn list_members(conn: &Connection) -> Result<Vec<Member>, Error> {
    let mut stmt = conn.prepare("SELECT id, trelloMemberId, name, description, avatar FROM member ORDER BY rowid")?;
    let rows = stmt.query_map([], |r| {
        Ok(Member {
            id: r.get(0)?,
            trello_member_id: opt_str(r, 1)?,
            name: str_(r, 2)?,
            description: opt_str(r, 3)?,
            avatar: r.get(4)?,
            ..Default::default()
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>()
}

/// One member including the avatar BLOB (`None` when it does not exist). The
/// desktop profile surface uses this for its preview.
pub fn get_member(conn: &Connection, id: i64) -> Result<Option<Member>, Error> {
    let mut stmt = conn.prepare("SELECT id, trelloMemberId, name, description, avatar FROM member WHERE id = ?")?;
    let mut rows = stmt.query_map(params![id], |r| {
        Ok(Member {
            id: r.get(0)?,
            trello_member_id: opt_str(r, 1)?,
            name: str_(r, 2)?,
            description: opt_str(r, 3)?,
            avatar: r.get(4)?,
            ..Default::default()
        })
    })?;
    Ok(rows.next().and_then(|row| row.ok()))
}

pub fn create_member(conn: &Connection, name: &str, description: Option<&str>) -> Result<i64, Error> {
    conn.execute(
        "INSERT INTO member (name, description) VALUES (?, ?)", params![name, description],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Updates the mutable Unity `UR_TkMember` fields. Avatar bytes have their own
/// upload surface; keeping this mutation text-only avoids needlessly rewriting
/// a BLOB when a user corrects a name or role.
pub fn save_member(conn: &Connection, id: i64, name: &str, description: Option<&str>) -> Result<usize, Error> {
    conn.execute(
        "UPDATE member SET name = ?, description = ? WHERE id = ?",
        params![name, description, id],
    )
}

/// Deletes a member and lets Unity's preserved foreign-key cascade remove its
/// card assignments. Returns the affected member row count for callers that
/// need to distinguish a stale id from a successful deletion.
pub fn remove_member(conn: &Connection, id: i64) -> Result<usize, Error> {
    conn.execute("DELETE FROM member WHERE id = ?", params![id])
}

pub fn save_member_avatar(conn: &Connection, id: i64, avatar: Option<&[u8]>) -> Result<usize, Error> {
    conn.execute("UPDATE member SET avatar = ? WHERE id = ?", params![avatar, id])
}

// --- Milestones (Unity: UR_TkMilestonesPanel / AddNewMilestone...) -----------------

/// Unity's `AddNewMilestoneCategory` default.
pub fn add_milestone_category(conn: &Connection, name: &str) -> Result<i64, Error> {
    conn.execute(
        "INSERT INTO milestonecategory (name) VALUES (?)", params![name],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Renames a category and optionally sets its color (`None` keeps the current one).
pub fn update_milestone_category(conn: &Connection, id: i64, name: &str, color: Option<&str>) -> Result<(), Error> {
    match color {
        Some(c) => conn.execute(
            "UPDATE milestonecategory SET name = ?, hasColor = 1, color = ? WHERE id = ?",
            params![name, c, id],
        ),
        None => conn.execute("UPDATE milestonecategory SET name = ? WHERE id = ?", params![name, id]),
    }?;
    Ok(())
}

/// Removes the category; DDL cascades its milestones and their card links.
pub fn remove_milestone_category(conn: &Connection, id: i64) -> Result<(), Error> {
    conn.execute("DELETE FROM milestonecategory WHERE id = ?", params![id]).map(|_| ())
}

/// Unity's `AddNewMilestone(categoryId, "New Milestone")`.
pub fn add_milestone(conn: &Connection, category_id: i64, name: &str) -> Result<i64, Error> {
    conn.execute(
        "INSERT INTO milestone (category_id, name) VALUES (?, ?)", params![category_id, name],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Updates the editable columns of a milestone (`UR_TkDatabaseManager.UpdateMilestone`).
pub fn save_milestone(conn: &Connection, m: &taskitty_model::Milestone) -> Result<(), Error> {
    conn.execute(
        "UPDATE milestone SET name = ?, description = ?, hasDueDate = ?, due_datetime = ?, done = ? WHERE id = ?",
        params![m.name, m.description, (if m.has_due_date { 1 } else { 0 }) as i64, m.due_datetime, (if m.done { 1 } else { 0 }) as i64, m.id],
    )?;
    Ok(())
}

pub fn toggle_milestone_done(conn: &Connection, id: i64) -> Result<bool, Error> {
    let current: bool = conn
        .query_row("SELECT done FROM milestone WHERE id = ?", params![id], |r| r.get::<_, i64>(0).map(|v| v != 0))
        .unwrap_or(false);
    conn.execute(
        "UPDATE milestone SET done = ? WHERE id = ?",
        params![(if !current { 1 } else { 0 }) as i64, id],
    )?;
    Ok(!current)
}

/// Removes the milestone and (via FK cascade on `card_milestone`) its card links.
pub fn remove_milestone(conn: &Connection, id: i64) -> Result<(), Error> {
    conn.execute("DELETE FROM milestone WHERE id = ?", params![id]).map(|_| ())
}

/// Imports a full default-milestone template (categories + milestones with
/// descriptions) in one transaction. Returns the number of created milestones.
pub fn import_milestones(conn: &mut Connection, cats: &[taskitty_model::TemplateCategory]) -> Result<usize, Error> {
    let tx = conn.transaction()?;
    let mut count = 0usize;
    for cat in cats {
        if cat.name.trim().is_empty() || cat.milestones.is_empty() { continue; }
        tx.execute("INSERT INTO milestonecategory (name) VALUES (?)", params![cat.name.trim()])?;
        let cid = tx.last_insert_rowid();
        for ms in &cat.milestones {
            if ms.name.trim().is_empty() { continue; }
            tx.execute(
                "INSERT INTO milestone (category_id, name, description) VALUES (?, ?, ?)",
                params![cid, ms.name.trim(), ms.description.as_deref()],
            )?;
            count += 1;
        }
    }
    tx.commit()?;
    Ok(count)
}

// --- Card ↔ milestone / member links ---------------------------------------------

/// Links a card to a milestone (no-ops when already linked).
pub fn link_card_to_milestone(conn: &Connection, card_id: i64, milestone_id: i64) -> Result<(), Error> {
    let existing: i64 = conn.query_row(
        "SELECT COUNT(*) FROM card_milestone WHERE card_id = ? AND milestone_id = ?",
        params![card_id, milestone_id], |r| r.get(0),
    )?;
    if existing == 0 {
        conn.execute(
            "INSERT INTO card_milestone (card_id, milestone_id) VALUES (?, ?)",
            params![card_id, milestone_id],
        )?;
        // An open task reopens a done milestone; a done one may complete it.
        let card_open = conn
            .query_row("SELECT done FROM card WHERE id = ?", params![card_id], |r| r.get::<_, i64>(0))
            .map(|v| v == 0)
            .unwrap_or(false);
        crate::milestone_sync::sync_milestone(conn, milestone_id, card_open)?;
    }
    Ok(())
}

pub fn unlink_card_from_milestone(conn: &Connection, card_id: i64, milestone_id: i64) -> Result<(), Error> {
    conn.execute(
        "DELETE FROM card_milestone WHERE card_id = ? AND milestone_id = ?",
        params![card_id, milestone_id],
    )?;
    // Removing the last open task may leave only done ones.
    crate::milestone_sync::sync_milestone(conn, milestone_id, false)?;
    Ok(())
}

/// Assigns a member to a card (no-ops when already assigned).
pub fn add_member_to_card(conn: &Connection, card_id: i64, member_id: i64) -> Result<(), Error> {
    let existing: i64 = conn.query_row(
        "SELECT COUNT(*) FROM card_member WHERE card_id = ? AND member_id = ?",
        params![card_id, member_id], |r| r.get(0),
    )?;
    if existing == 0 {
        conn.execute(
            "INSERT INTO card_member (card_id, member_id) VALUES (?, ?)",
            params![card_id, member_id],
        )?;
    }
    Ok(())
}

pub fn remove_member_from_card(conn: &Connection, card_id: i64, member_id: i64) -> Result<(), Error> {
    conn.execute(
        "DELETE FROM card_member WHERE card_id = ? AND member_id = ?",
        params![card_id, member_id],
    )?;
    Ok(())
}

/// Assigns a member to a board (no-ops when already assigned).
pub fn add_member_to_board(conn: &Connection, board_id: i64, member_id: i64) -> Result<(), Error> {
    let existing: i64 = conn.query_row(
        "SELECT COUNT(*) FROM board_member WHERE board_id = ? AND member_id = ?",
        params![board_id, member_id], |r| r.get(0),
    )?;
    if existing == 0 {
        conn.execute(
            "INSERT INTO board_member (board_id, member_id) VALUES (?, ?)",
            params![board_id, member_id],
        )?;
    }
    Ok(())
}

pub fn remove_member_from_board(conn: &Connection, board_id: i64, member_id: i64) -> Result<(), Error> {
    conn.execute(
        "DELETE FROM board_member WHERE board_id = ? AND member_id = ?",
        params![board_id, member_id],
    )?;
    Ok(())
}

// --- Attachments -----------------------------------------------------------------

/// Inserts an attachment row and links it to the card. A card may carry any
/// number of attachments (card 122): uploads accumulate, so pasting a new
/// image keeps the ones already on the card — remove them explicitly with
/// [`remove_attachment`]. Returns the new id.
pub fn add_attachment(conn: &Connection, card_id: i64, name: &str, data: &[u8]) -> Result<i64, Error> {
    conn.query_row(
        "SELECT id FROM card WHERE id = ? AND deleted = 0", params![card_id], |r| r.get::<_, i64>(0),
    )?;

    let now = now_utc();
    if crate::attachment_store::uses_managed_storage(conn)? {
        let key = crate::attachment_store::store_new(conn, data)?;
        conn.execute(
            "INSERT INTO attachment (name, file, filePath, addedDateTime) VALUES (?, NULL, ?, ?)",
            params![name, key, now],
        )?;
    } else {
        conn.execute(
            "INSERT INTO attachment (name, file, addedDateTime) VALUES (?, ?, ?)",
            params![name, data, now],
        )?;
    }
    let id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO card_attachment (card_id, attachment_id) VALUES (?, ?)",
        params![card_id, id],
    )?;
    Ok(id)
}

/// Adds an attachment to the card and makes it the cover by default when its bytes
/// sniff as a known image format (card 213). Non-image uploads leave any existing
/// cover untouched. Returns the new id.
pub fn add_attachment_with_default_cover(conn: &Connection, card_id: i64, name: &str, data: &[u8]) -> Result<i64, Error> {
    let id = add_attachment(conn, card_id, name, data)?;
    if crate::query::image_mime(data).is_some() {
        set_card_cover(conn, card_id, Some(id))?;
    }
    Ok(id)
}

/// Stores a standalone attachment and links it to a comment. Comment uploads do
/// not replace card attachments: a review can retain both the current capture
/// (card cover) and its proposed redesign (comment attachment).
pub fn add_comment_attachment(conn: &Connection, comment_id: i64, name: &str, data: &[u8]) -> Result<i64, Error> {
    conn.query_row("SELECT id FROM comment WHERE id = ?", params![comment_id], |r| r.get::<_, i64>(0))?;
    let now = now_utc();
    if crate::attachment_store::uses_managed_storage(conn)? {
        let key = crate::attachment_store::store_new(conn, data)?;
        conn.execute(
            "INSERT INTO attachment (name, file, filePath, addedDateTime) VALUES (?, NULL, ?, ?)",
            params![name, key, now],
        )?;
    } else {
        conn.execute(
            "INSERT INTO attachment (name, file, addedDateTime) VALUES (?, ?, ?)",
            params![name, data, now],
        )?;
    }
    let id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO comment_attachment (comment_id, attachment_id) VALUES (?, ?)",
        params![comment_id, id],
    )?;
    Ok(id)
}

/// Unlinks an attachment from its card and deletes the row. FK cascades clear
/// comment/note links; a card cover pointing at it is nulled out by the DDL.
pub fn remove_attachment(conn: &Connection, attachment_id: i64) -> Result<(), Error> {
    conn.execute("DELETE FROM card_attachment WHERE attachment_id = ?", params![attachment_id])?;
    conn.execute("DELETE FROM attachment WHERE id = ?", params![attachment_id]).map(|_| ())
}

/// Inserts an unlinked attachment row into the workspace media library (card 71).
/// The caller validates that `data` is a known image format; nothing links the
/// row to a card, comment or note. Returns the new id.
pub fn add_media_item(conn: &Connection, name: &str, data: &[u8]) -> Result<i64, Error> {
    let now = now_utc();
    conn.execute(
        "INSERT INTO attachment (name, file, addedDateTime) VALUES (?, ?, ?)",
        params![name, data, now],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Removes a media-library item. Returns `true` when the row was deleted and
/// `false` when it is unknown or still linked to a card/comment/note (those
/// flows own their attachments, so deletion is refused as a no-op).
pub fn remove_media_item(conn: &Connection, attachment_id: i64) -> Result<bool, Error> {
    let linked: i64 = conn.query_row(
        "SELECT (SELECT COUNT(*) FROM card_attachment WHERE attachment_id = ?) \
         + (SELECT COUNT(*) FROM comment_attachment WHERE attachment_id = ?) \
         + (SELECT COUNT(*) FROM note_attachment WHERE attachment_id = ?)",
        params![attachment_id, attachment_id, attachment_id],
        |r| r.get(0),
    )?;
    if linked > 0 { return Ok(false); }
    let n = conn.execute("DELETE FROM attachment WHERE id = ?", params![attachment_id])?;
    Ok(n > 0)
}

/// Persists the non-BLOB metadata on an existing attachment. File contents and
/// thumbnail data are intentionally left untouched by this editor operation.
pub fn save_attachment_metadata(conn: &Connection, attachment: &taskitty_model::Attachment) -> Result<(), Error> {
    conn.execute(
        "UPDATE attachment SET name = ?, description = ?, filePath = ?, isAbsolutePath = ?, assetGUID = ?, link = ? WHERE id = ?",
        params![attachment.name, attachment.description, attachment.file_path, attachment.is_absolute_path as i64, attachment.asset_guid, attachment.link, attachment.id],
    ).map(|_| ())
}

pub fn set_card_cover(conn: &Connection, task_id: i64, attachment_id: Option<i64>) -> Result<(), Error> {
    if let Some(attachment_id) = attachment_id {
        conn.query_row("SELECT ca.attachment_id FROM card_attachment ca JOIN card c ON c.id = ca.card_id WHERE ca.card_id = ? AND ca.attachment_id = ? AND c.deleted = 0", params![task_id, attachment_id], |r| r.get::<_, i64>(0))?;
    }
    conn.execute("UPDATE card SET coverAttachmentId = ? WHERE id = ? AND deleted = 0", params![attachment_id, task_id]).map(|_| ())
}
