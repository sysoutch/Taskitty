//! Cross-workspace moves: relocate a task, list or board from one workspace
//! database into another registered workspace database.
//!
//! Same-workspace moves stay in [`crate::mutate`]; this module handles the
//! cross-database case where ids cannot be preserved and every reference has
//! to be resolved (or recreated) in the destination:
//! - tags are remapped by name within the target board, created when missing;
//! - members and comment authors are remapped by name workspace-wide, created
//!   when missing (avatar BLOB included);
//! - comments, checklists/todos and attachments (including the card cover) are
//!   copied row-for-row with their links rewired to the new ids.
//! Milestone links are intentionally not carried over: milestones belong to a
//! workspace's project timeline and have no cross-workspace identity.

use crate::sql::{params, Connection};

use crate::mutate;

/// One card row read from the source database (every field that survives a move).
struct CardRow {
    name: Option<String>,
    description: Option<String>,
    has_color: i64,
    color: Option<String>,
    hidden: i64,
    done: i64,
    doing: i64,
    onhold: i64,
    released: i64,
    added_datetime: Option<String>,
    added_in_version: Option<String>,
    edited_datetime: Option<String>,
    edited_in_version: Option<String>,
    repeat: i64,
    repeat_interval: Option<i64>,
    repeat_unit: Option<String>,
    repeat_day_of_week: Option<i64>,
    repeat_ordinal_in_month: Option<i64>,
    repeat_month_of_year: Option<i64>,
    repeat_end_datetime: Option<String>,
    has_start_date: i64,
    start_datetime: Option<String>,
    has_due_date: i64,
    due_datetime: Option<String>,
    use_estimated_completion_duration: i64,
    min_estimated_completion_time_unit: Option<String>,
    min_estimated_completion_time: f64,
    max_estimated_completion_time_unit: Option<String>,
    max_estimated_completion_time: f64,
    done_in_version: Option<String>,
    released_in_version: Option<String>,
    done_datetime: Option<String>,
    released_datetime: Option<String>,
    last_activity_datetime: Option<String>,
    author_id: Option<i64>,
    cover_attachment_id: Option<i64>,
}

fn read_card(conn: &Connection, task_id: i64) -> Result<CardRow, rusqlite::Error> {
    conn.query_row(
        "SELECT name, description, hasColor, color, hidden, done, doing, onhold, released, \
                added_datetime, addedInVersion, edited_datetime, editedInVersion, \
                repeat, repeat_interval, repeat_unit, repeat_day_of_week, repeat_ordinal_in_month, \
                repeat_month_of_year, repeat_endDateTime, hasStartDate, start_datetime, hasDueDate, due_datetime, \
                useEstimatedCompletionDuration, minEstimatedCompletionTimeUnit, minEstimatedCompletionTime, \
                maxEstimatedCompletionTimeUnit, maxEstimatedCompletionTime, doneInVersion, releasedInVersion, \
                done_datetime, released_datetime, last_activity_datetime, author_id, coverAttachmentId \
         FROM card WHERE id = ? AND deleted = 0",
        params![task_id],
        |r| {
            Ok(CardRow {
                name: r.get(0)?,
                description: r.get(1)?,
                has_color: r.get(2)?,
                color: r.get(3)?,
                hidden: r.get(4)?,
                done: r.get(5)?,
                doing: r.get(6)?,
                onhold: r.get(7)?,
                released: r.get(8)?,
                added_datetime: r.get(9)?,
                added_in_version: r.get(10)?,
                edited_datetime: r.get(11)?,
                edited_in_version: r.get(12)?,
                repeat: r.get(13)?,
                repeat_interval: r.get(14)?,
                repeat_unit: r.get(15)?,
                repeat_day_of_week: r.get(16)?,
                repeat_ordinal_in_month: r.get(17)?,
                repeat_month_of_year: r.get(18)?,
                repeat_end_datetime: r.get(19)?,
                has_start_date: r.get(20)?,
                start_datetime: r.get(21)?,
                has_due_date: r.get(22)?,
                due_datetime: r.get(23)?,
                use_estimated_completion_duration: r.get(24)?,
                min_estimated_completion_time_unit: r.get(25)?,
                // REAL columns (query.rs `f64_` semantics): NULL falls back to 0.0.
                min_estimated_completion_time: { let v: Option<f64> = r.get(26)?; v.unwrap_or(0.0) },
                max_estimated_completion_time_unit: r.get(27)?,
                max_estimated_completion_time: { let v: Option<f64> = r.get(28)?; v.unwrap_or(0.0) },
                done_in_version: r.get(29)?,
                released_in_version: r.get(30)?,
                done_datetime: r.get(31)?,
                released_datetime: r.get(32)?,
                last_activity_datetime: r.get(33)?,
                author_id: r.get(34)?,
                cover_attachment_id: r.get(35)?,
            })
        },
    )
}

/// Resolves a source member into the destination workspace by name, creating
/// it (with avatar) when no match exists.
fn ensure_member(dst: &Connection, src: &Connection, member_id: i64) -> Result<i64, rusqlite::Error> {
    let (name, description, avatar): (String, Option<String>, Option<Vec<u8>>) = src.query_row(
        "SELECT name, description, avatar FROM member WHERE id = ?",
        params![member_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if let Ok(id) = dst.query_row(
        "SELECT id FROM member WHERE LOWER(name) = LOWER(?)",
        params![name],
        |r| r.get(0),
    ) {
        return Ok(id);
    }
    dst.execute(
        "INSERT INTO member (name, description, avatar) VALUES (?, ?, ?)",
        params![name, description, avatar],
    )?;
    Ok(dst.last_insert_rowid())
}

/// Resolves a source board tag into `board_id` of the destination workspace by
/// name, creating it (with color and estimate fields) when missing.
pub(crate) fn ensure_tag(dst: &Connection, src: &Connection, board_id: i64, tag_id: i64) -> Result<i64, rusqlite::Error> {
    let t = src.query_row(
        "SELECT name, color, useEstimatedCompletionDuration, minEstimatedCompletionTime, \
                 minEstimatedCompletionTimeUnit, maxEstimatedCompletionTime, maxEstimatedCompletionTimeUnit \
         FROM tag WHERE id = ? AND deleted = 0",
        params![tag_id],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, f64>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, f64>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        },
    )?;
    if let Ok(id) = dst.query_row(
        "SELECT id FROM tag WHERE board_id = ? AND LOWER(name) = LOWER(?) AND deleted = 0",
        params![board_id, t.0],
        |r| r.get(0),
    ) {
        return Ok(id);
    }
    dst.execute(
        "INSERT INTO tag (board_id, name, color, useEstimatedCompletionDuration, minEstimatedCompletionTime, \
                 minEstimatedCompletionTimeUnit, maxEstimatedCompletionTime, maxEstimatedCompletionTimeUnit) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        params![board_id, t.0, t.1, t.2, t.3, t.4, t.5, t.6],
    )?;
    Ok(dst.last_insert_rowid())
}

/// Copies one attachment row into the destination workspace and returns its new id.
fn copy_attachment(dst: &Connection, src: &Connection, attachment_id: i64) -> Result<i64, rusqlite::Error> {
    let a = src.query_row(
        "SELECT name, description, file, thumbnailImage, isGif, width, height, filePath, \
                isAbsolutePath, assetGUID, link, addedDateTime FROM attachment WHERE id = ?",
        params![attachment_id],
        |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<Vec<u8>>>(2)?,
                r.get::<_, Option<Vec<u8>>>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, i64>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, Option<String>>(10)?,
                r.get::<_, Option<String>>(11)?,
            ))
        },
    )?;
    dst.execute(
        "INSERT INTO attachment (name, description, file, thumbnailImage, isGif, width, height, filePath, \
                 isAbsolutePath, assetGUID, link, addedDateTime) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![a.0, a.1, a.2, a.3, a.4, a.5, a.6, a.7, a.8, a.9, a.10, a.11],
    )?;
    Ok(dst.last_insert_rowid())
}

/// Copies one card from `src` into `target_list_id` of the destination database
/// (which must already be inside a transaction) and returns the new card id.
/// Comments, checklists/todos, attachments (including the cover), tags and
/// members are carried over with their references remapped; milestone links
/// are dropped on purpose (see module docs).
fn copy_card_into(
    dst: &Connection,
    src: &Connection,
    task_id: i64,
    target_list_id: i64,
) -> Result<i64, rusqlite::Error> {
    let card = read_card(src, task_id)?;
    let target_board_id: i64 = dst.query_row(
        "SELECT board_id FROM list WHERE id = ? AND deleted = 0",
        params![target_list_id],
        |r| r.get(0),
    )?;
    let position: i64 = dst.query_row(
        "SELECT COALESCE(MAX(position), -1) + 1 FROM card WHERE list_id = ? AND deleted = 0",
        params![target_list_id],
        |r| r.get(0),
    )?;

    // Author (workspace-wide member) — remap or create.
    let author = card.author_id.map(|id| ensure_member(dst, src, id)).transpose()?;

    // Attachments: everything linked to the card plus its cover, deduplicated.
    let attachment_ids: Vec<i64> = {
        let mut s = src.prepare("SELECT attachment_id FROM card_attachment WHERE card_id = ?")?;
        let ids = s.query_map(params![task_id], |r| r.get::<_, i64>(0))?;
        let mut v: Vec<i64> = ids.collect::<Result<Vec<_>, _>>()?;
        if let Some(cover) = card.cover_attachment_id {
            if !v.contains(&cover) {
                v.push(cover);
            }
        }
        v
    };

    // Insert the card row itself (every surviving column, including the
    // added/edited/released timestamps and version stamps).
    dst.execute(
        "INSERT INTO card (list_id, position, name, description, hasColor, color, hidden, done, doing, onhold, \
                released, added_datetime, addedInVersion, edited_datetime, editedInVersion, \
                repeat, repeat_interval, repeat_unit, repeat_day_of_week, repeat_ordinal_in_month, \
                repeat_month_of_year, repeat_endDateTime, hasStartDate, start_datetime, hasDueDate, due_datetime, \
                useEstimatedCompletionDuration, minEstimatedCompletionTimeUnit, minEstimatedCompletionTime, \
                maxEstimatedCompletionTimeUnit, maxEstimatedCompletionTime, doneInVersion, releasedInVersion, \
                done_datetime, released_datetime, last_activity_datetime, author_id) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            target_list_id, position, card.name, card.description, card.has_color, card.color, card.hidden,
            card.done, card.doing, card.onhold, card.released,
            card.added_datetime, card.added_in_version, card.edited_datetime, card.edited_in_version,
            card.repeat, card.repeat_interval, card.repeat_unit,
            card.repeat_day_of_week, card.repeat_ordinal_in_month, card.repeat_month_of_year, card.repeat_end_datetime,
            card.has_start_date, card.start_datetime, card.has_due_date, card.due_datetime,
            card.use_estimated_completion_duration, card.min_estimated_completion_time_unit,
            card.min_estimated_completion_time, card.max_estimated_completion_time_unit,
            card.max_estimated_completion_time, card.done_in_version, card.released_in_version,
            card.done_datetime, card.released_datetime, card.last_activity_datetime, author,
        ],
    )?;
    let new_id = dst.last_insert_rowid();

    // Attachments: copy each once, rewire links and the cover.
    let mut copied_attachments: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();
    for old in &attachment_ids {
        if copied_attachments.contains_key(old) {
            continue;
        }
        let new_att = copy_attachment(dst, src, *old)?;
        dst.execute(
            "INSERT INTO card_attachment (card_id, attachment_id) VALUES (?, ?)",
            params![new_id, new_att],
        )?;
        copied_attachments.insert(*old, new_att);
    }
    if let Some(old_cover) = card.cover_attachment_id {
        if let Some(&new_cover) = copied_attachments.get(&old_cover) {
            dst.execute(
                "UPDATE card SET coverAttachmentId = ? WHERE id = ?",
                params![new_cover, new_id],
            )?;
        }
    }

    // Comments (in original order), with their attachments.
    let comments: Vec<(i64, Option<i64>, String, String, Option<String>, Option<String>, Option<String>)> = {
        let mut s = src.prepare(
            "SELECT id, author_id, message, added_datetime, addedInVersion, edited_datetime, editedInVersion \
             FROM comment WHERE card_id = ? ORDER BY rowid",
        )?;
        let rows = s.query_map(params![task_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for (old_comment_id, author_id, message, added, added_v, edited, edited_v) in comments {
        let comment_author = author_id.map(|id| ensure_member(dst, src, id)).transpose()?;
        dst.execute(
            "INSERT INTO comment (card_id, author_id, message, added_datetime, addedInVersion, \
                    edited_datetime, editedInVersion) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![new_id, comment_author, message, added, added_v, edited, edited_v],
        )?;
        let new_comment_id = dst.last_insert_rowid();

        // Comment attachments (deduplicated against the card's set).
        let mut s2 = src.prepare("SELECT attachment_id FROM comment_attachment WHERE comment_id = ?")?;
        let att_ids = s2.query_map(params![old_comment_id], |r| r.get::<_, i64>(0))?;
        for old in att_ids.collect::<Result<Vec<_>, _>>()? {
            if !copied_attachments.contains_key(&old) {
                let new_att = copy_attachment(dst, src, old)?;
                copied_attachments.insert(old, new_att);
            }
            if let Some(&new_att) = copied_attachments.get(&old) {
                dst.execute(
                    "INSERT INTO comment_attachment (comment_id, attachment_id) VALUES (?, ?)",
                    params![new_comment_id, new_att],
                )?;
            }
        }
    }

    // Checklists and todos.
    let checklists: Vec<(i64, i64, String)> = {
        let mut s = src.prepare(
            "SELECT id, position, name FROM checklist WHERE card_id = ? ORDER BY position, rowid",
        )?;
        let rows = s.query_map(params![task_id], |r| Ok((r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for (old_checklist_id, pos, name) in checklists {
        dst.execute(
            "INSERT INTO checklist (position, name, card_id) VALUES (?, ?, ?)",
            params![pos, name, new_id],
        )?;
        let new_checklist_id = dst.last_insert_rowid();

        let mut s2 = src.prepare("SELECT position, name, done FROM todo WHERE checklist_id = ? ORDER BY position, rowid")?;
        let todos = s2.query_map(params![old_checklist_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?;
        for (t_pos, t_name, t_done) in todos.collect::<Result<Vec<_>, _>>()? {
            dst.execute(
                "INSERT INTO todo (position, name, done, checklist_id) VALUES (?, ?, ?, ?)",
                params![t_pos, t_name, t_done, new_checklist_id],
            )?;
        }
    }

    // Tags (board-scoped: remap by name into the target board).
    {
        let mut s = src.prepare("SELECT tag_id FROM card_tag WHERE card_id = ? AND deleted = 0")?;
        let tag_ids = s.query_map(params![task_id], |r| r.get::<_, i64>(0))?;
        for old in tag_ids.collect::<Result<Vec<_>, _>>()? {
            let new_tag = ensure_tag(dst, src, target_board_id, old)?;
            dst.execute(
                "INSERT INTO card_tag (card_id, tag_id, deleted) VALUES (?, ?, 0)",
                params![new_id, new_tag],
            )?;
        }
    }

    // Card members.
    {
        let mut s = src.prepare("SELECT member_id FROM card_member WHERE card_id = ?")?;
        let member_ids = s.query_map(params![task_id], |r| r.get::<_, i64>(0))?;
        for old in member_ids.collect::<Result<Vec<_>, _>>()? {
            let new_member = ensure_member(dst, src, old)?;
            dst.execute(
                "INSERT INTO card_member (card_id, member_id) VALUES (?, ?)",
                params![new_id, new_member],
            )?;
        }
    }

    Ok(new_id)
}

/// Moves one task from the source workspace into `target_list_id` of another
/// workspace database. Returns the new card id in the destination. The copy is
/// committed before the source row is deleted, so a failure mid-copy leaves the
/// source untouched; if the final state update fails the move itself has already
/// completed (the card simply keeps its old flags).
pub fn move_task(
    src: &Connection,
    task_id: i64,
    dst: &mut Connection,
    target_list_id: i64,
) -> Result<i64, rusqlite::Error> {
    // Validate both ends before touching anything.
    read_card(src, task_id)?;
    dst.query_row(
        "SELECT id FROM list WHERE id = ? AND deleted = 0",
        params![target_list_id],
        |r| r.get::<_, i64>(0),
    )?;

    let tx = dst.transaction()?;
    let new_id = copy_card_into(&tx, src, task_id, target_list_id)?;
    tx.commit()?;

    // The destination copy is durable now; drop the source card.
    mutate::delete_task(src, task_id)?;
    Ok(new_id)
}

/// Moves a list (and all of its cards) from the source workspace to
/// `target_board_id` in another workspace database. Returns the new list id on
/// the destination side. The list keeps its name, color and hidden state; each
/// card is copied with full fidelity via [`copy_card_into`].
pub fn move_list(
    src: &Connection,
    list_id: i64,
    dst: &mut Connection,
    target_board_id: i64,
) -> Result<i64, rusqlite::Error> {
    // Validate both ends before touching anything.
    src.query_row("SELECT id FROM list WHERE id = ? AND deleted = 0", params![list_id], |r| r.get::<_, i64>(0))?;
    dst.query_row(
        "SELECT id FROM board WHERE id = ? AND deleted = 0",
        params![target_board_id],
        |r| r.get::<_, i64>(0),
    )?;

    let tx = dst.transaction()?;
    let new_list_id = copy_list_into(src, list_id, &tx, target_board_id)?;
    tx.commit()?;

    // The destination copy is durable now; drop the source list (cards cascade).
    mutate::remove_list(src, list_id)?;
    Ok(new_list_id)
}

/// Copies a list and all of its cards (full fidelity, see [`copy_card_into`])
/// to the end of `target_board_id`. `dst` must already be inside a
/// transaction; it may be the same connection as `src` (a same-workspace copy):
/// every source read is collected before the matching writes.
pub fn copy_list_into(src: &Connection, list_id: i64, dst: &Connection, target_board_id: i64) -> Result<i64, rusqlite::Error> {
    let (name, has_color, color, hidden): (String, i64, Option<String>, i64) = src.query_row(
        "SELECT name, hasColor, color, hidden FROM list WHERE id = ? AND deleted = 0",
        params![list_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let position: i64 = dst.query_row(
        "SELECT COALESCE(MAX(position), -1) + 1 FROM list WHERE board_id = ? AND deleted = 0",
        params![target_board_id],
        |r| r.get(0),
    )?;
    dst.execute(
        "INSERT INTO list (board_id, position, name, hasColor, color, hidden) VALUES (?, ?, ?, ?, ?, ?)",
        params![target_board_id, position, name, has_color, color, hidden],
    )?;
    let new_list_id = dst.last_insert_rowid();

    // All cards in their original order.
    let ids: Vec<i64> = {
        let mut s = src.prepare("SELECT id FROM card WHERE list_id = ? AND deleted = 0 ORDER BY position, rowid")?;
        let ids = s.query_map(params![list_id], |r| r.get::<_, i64>(0))?;
        ids.collect::<Result<Vec<_>, _>>()?
    };
    let mut card_map = std::collections::HashMap::new();
    for id in ids {
        card_map.insert(id, copy_card_into(dst, src, id, new_list_id)?);
    }
    // Task links between the copied cards come along; links to cards left behind do not.
    crate::links::copy_links_within(src, dst, &card_map)?;
    Ok(new_list_id)
}

/// One board row read from the source database.
struct BoardRow {
    name: Option<String>,
    description: Option<String>,
    has_bg_color: i64,
    bg_color: Option<String>,
    bg_image: Option<Vec<u8>>,
    auto_assign_suggested_tags: i64,
    color_cards_by_first_tag: i64,
    move_done: i64,
    move_done_list_id: Option<i64>,
    move_doing: i64,
    move_doing_list_id: Option<i64>,
    move_hold: i64,
    move_hold_list_id: Option<i64>,
}

/// Moves a board (lists, tags, members and all cards) from the source workspace
/// into another workspace database. Returns the new board id on the destination
/// side. The board keeps its name, description, background and workflow rules —
/// rule target lists are remapped to the copied lists, and a rule whose target
/// list was deleted in the source is disabled rather than left dangling.
pub fn move_board(src: &Connection, board_id: i64, dst: &mut Connection) -> Result<i64, rusqlite::Error> {
    let tx = dst.transaction()?;
    let new_board_id = copy_board_into(src, board_id, &tx)?;
    tx.commit()?;

    // The destination copy is durable now; drop the source board (lists, cards and tags cascade).
    mutate::remove_board(src, board_id)?;
    Ok(new_board_id)
}

/// Copies a board with its tags, lists, members, cards and workflow rules into
/// `dst` (already inside a transaction; may be the same connection as `src`
/// for a same-workspace copy). Returns the new board id.
pub fn copy_board_into(src: &Connection, board_id: i64, tx: &Connection) -> Result<i64, rusqlite::Error> {
    let b = src.query_row(
        "SELECT name, description, hasBackgroundColor, backgroundColor, backgroundImage, autoAssignSuggestedTags, \
                colorCardsByFirstTag, moveCardOnMarkDone, moveCardOnMarkDoneToListId, moveCardOnMarkDoing, \
                moveCardOnMarkDoingToListId, moveCardOnMarkOnHold, moveCardOnMarkOnHoldToListId FROM board WHERE id = ? AND deleted = 0",
        params![board_id],
        |r| {
            Ok(BoardRow {
                name: r.get(0)?,
                description: r.get(1)?,
                has_bg_color: r.get(2)?,
                bg_color: r.get(3)?,
                bg_image: r.get(4)?,
                auto_assign_suggested_tags: r.get(5)?,
                color_cards_by_first_tag: r.get(6)?,
                move_done: r.get(7)?,
                move_done_list_id: r.get(8)?,
                move_doing: r.get(9)?,
                move_doing_list_id: r.get(10)?,
                move_hold: r.get(11)?,
                move_hold_list_id: r.get(12)?,
            })
        },
    )?;

    // New board at the end of the destination sidebar (workflow rules are set
    // below once the copied lists exist).
    let position: i64 = tx.query_row(
        "SELECT COALESCE(MAX(position), -1) + 1 FROM board WHERE deleted = 0",
        [],
        |r| r.get(0),
    )?;
    tx.execute(
        "INSERT INTO board (position, name, description, hasBackgroundColor, backgroundColor, \
                backgroundImage, autoAssignSuggestedTags, colorCardsByFirstTag) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        params![position, b.name, b.description, b.has_bg_color, b.bg_color, b.bg_image, b.auto_assign_suggested_tags, b.color_cards_by_first_tag],
    )?;
    let new_board_id = tx.last_insert_rowid();

    // Tags: copy every one and build the old→new map.
    {
        let mut s = src.prepare("SELECT id FROM tag WHERE board_id = ? AND deleted = 0 ORDER BY rowid")?;
        let ids = s.query_map(params![board_id], |r| r.get::<_, i64>(0))?;
        for old in ids.collect::<Result<Vec<_>, _>>()? {
            ensure_tag(&tx, src, new_board_id, old)?;
        }
    }

    // Lists: copy them in order and build the map.
    let mut list_map: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();
    {
        let mut s = src.prepare(
            "SELECT id, name, hasColor, color, hidden FROM list WHERE board_id = ? AND deleted = 0 \
             ORDER BY position, rowid",
        )?;
        let rows = s.query_map(params![board_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?;
        for (i, row) in rows.collect::<Result<Vec<_>, _>>()?.into_iter().enumerate() {
            tx.execute(
                "INSERT INTO list (board_id, position, name, hasColor, color, hidden) VALUES (?, ?, ?, ?, ?, ?)",
                params![new_board_id, i as i64, row.1, row.2, row.3, row.4],
            )?;
            list_map.insert(row.0, tx.last_insert_rowid());
        }
    }

    // Board members (remapped by name).
    {
        let mut s = src.prepare("SELECT member_id FROM board_member WHERE board_id = ?")?;
        let ids = s.query_map(params![board_id], |r| r.get::<_, i64>(0))?;
        for old in ids.collect::<Result<Vec<_>, _>>()? {
            let new = ensure_member(&tx, src, old)?;
            tx.execute(
                "INSERT INTO board_member (board_id, member_id) VALUES (?, ?)",
                params![new_board_id, new],
            )?;
        }
    }

    // Cards: per source list (in order), copy each card into the mapped list.
    let mut card_map = std::collections::HashMap::new();
    for (&old_list_id, &new_list_id) in &list_map {
        let mut s = src.prepare("SELECT id FROM card WHERE list_id = ? AND deleted = 0 ORDER BY position, rowid")?;
        let ids = s.query_map(params![old_list_id], |r| r.get::<_, i64>(0))?;
        for id in ids.collect::<Result<Vec<_>, _>>()? {
            card_map.insert(id, copy_card_into(&tx, src, id, new_list_id)?);
        }
    }
    // Task links between the copied cards come along; links leaving the board do not.
    crate::links::copy_links_within(src, &tx, &card_map)?;

    // Workflow rules: remap target lists to the copied ones; disable a rule
    // whose target list no longer exists.
    let remap = |enabled: i64, target: Option<i64>| -> (i64, Option<i64>) {
        match (enabled != 0, target.and_then(|t| list_map.get(&t).copied())) {
            (true, Some(list)) => (1, Some(list)),
            _ => (0, None),
        }
    };
    let (d_on, d_list) = remap(b.move_done, b.move_done_list_id);
    let (g_on, g_list) = remap(b.move_doing, b.move_doing_list_id);
    let (h_on, h_list) = remap(b.move_hold, b.move_hold_list_id);
    tx.execute(
        "UPDATE board SET moveCardOnMarkDone = ?, moveCardOnMarkDoneToListId = ?, \
                moveCardOnMarkDoing = ?, moveCardOnMarkDoingToListId = ?, \
                moveCardOnMarkOnHold = ?, moveCardOnMarkOnHoldToListId = ? WHERE id = ?",
        params![d_on, d_list, g_on, g_list, h_on, h_list, new_board_id],
    )?;
    Ok(new_board_id)
}

/// Duplicates a list inside its own workspace (card 246), placed right after
/// the original (or at the end of `target_board_id` when given) and named
/// "<name> (copy)". Cards keep comments, checklists, attachments, tags and
/// members. Returns the new list id.
pub fn copy_list(conn: &mut Connection, list_id: i64, target_board_id: Option<i64>) -> Result<i64, rusqlite::Error> {
    let (board_id, position, name): (i64, i64, String) = conn.query_row(
        "SELECT board_id, position, name FROM list WHERE id = ? AND deleted = 0",
        params![list_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let target = target_board_id.unwrap_or(board_id);
    let tx = conn.transaction()?;
    let new_id = copy_list_into(&tx, list_id, &tx, target)?;
    tx.execute("UPDATE list SET name = ? WHERE id = ?", params![format!("{name} (copy)"), new_id])?;
    if target == board_id {
        // Slot the copy in directly after the original.
        tx.execute(
            "UPDATE list SET position = position + 1 WHERE board_id = ? AND deleted = 0 AND position > ? AND id != ?",
            params![board_id, position, new_id],
        )?;
        tx.execute("UPDATE list SET position = ? WHERE id = ?", params![position + 1, new_id])?;
    }
    tx.commit()?;
    Ok(new_id)
}

/// Duplicates a board inside its own workspace (card 246) as "<name> (copy)"
/// at the end of the sidebar, with tags, lists, members, cards and workflow
/// rules. Returns the new board id.
pub fn copy_board(conn: &mut Connection, board_id: i64) -> Result<i64, rusqlite::Error> {
    let name: Option<String> = conn.query_row("SELECT name FROM board WHERE id = ? AND deleted = 0", params![board_id], |r| r.get(0))?;
    let tx = conn.transaction()?;
    let new_id = copy_board_into(&tx, board_id, &tx)?;
    tx.execute("UPDATE board SET name = ? WHERE id = ?", params![format!("{} (copy)", name.unwrap_or_default()), new_id])?;
    tx.commit()?;
    Ok(new_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn open_db() -> db::AppDb {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("taskitty-xws-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.sqlite");
        let _ = std::fs::remove_file(&path); // start clean on every run
        db::AppDb::open(&path).expect("Unity DDL must apply cleanly")
    }

    /// Seeds a workspace with one board, two lists, a tag, a member and one card
    /// carrying a comment (with attachment), a checklist/todo, cover image, tag
    /// and member links. Returns `(board_id, list_a, list_b, task_id)`.
    fn seed(dbh: &db::AppDb) -> (i64, i64, i64, i64) {
        dbh.with_conn(|c| {
            c.execute("INSERT INTO board (position, name) VALUES (0, 'Src')", []).unwrap();
            let board_id = c.last_insert_rowid();
            c.execute("INSERT INTO list (board_id, position, name) VALUES (?, 0, 'A')", params![board_id]).unwrap();
            let list_a = c.last_insert_rowid();
            c.execute("INSERT INTO list (board_id, position, name) VALUES (?, 1, 'B')", params![board_id]).unwrap();
            let list_b = c.last_insert_rowid();
            c.execute(
                "INSERT INTO tag (board_id, name, color) VALUES (?, 'bug', '#ff0000')",
                params![board_id],
            )
            .unwrap();
            let tag_id = c.last_insert_rowid();
            c.execute("INSERT INTO member (name, description) VALUES ('Alice', NULL)", []).unwrap();
            let member_id = c.last_insert_rowid();
            c.execute(
                "INSERT INTO card (list_id, position, name, author_id) VALUES (?, 0, 'Card one', ?)",
                params![list_a, member_id],
            )
            .unwrap();
            let task_id = c.last_insert_rowid();

            // Comment with its own attachment.
            c.execute(
                "INSERT INTO comment (card_id, author_id, message, added_datetime) \
                 VALUES (?, ?, 'hello', '2026-01-01T00:00:00Z')",
                params![task_id, member_id],
            )
            .unwrap();
            let comment_id = c.last_insert_rowid();
            c.execute(
                "INSERT INTO attachment (name, file, addedDateTime) VALUES ('note.txt', X'74657874', '2026-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
            let comment_att = c.last_insert_rowid();
            c.execute(
                "INSERT INTO comment_attachment (comment_id, attachment_id) VALUES (?, ?)",
                params![comment_id, comment_att],
            )
            .unwrap();

            // Card cover image.
            c.execute(
                "INSERT INTO attachment (name, file, addedDateTime) VALUES ('pic.png', X'89504e47', '2026-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
            let cover = c.last_insert_rowid();
            c.execute(
                "INSERT INTO card_attachment (card_id, attachment_id) VALUES (?, ?)",
                params![task_id, cover],
            )
            .unwrap();
            c.execute("UPDATE card SET coverAttachmentId = ? WHERE id = ?", params![cover, task_id]).unwrap();

            // Checklist + todo.
            c.execute(
                "INSERT INTO checklist (position, name, card_id) VALUES (0, 'Steps', ?)",
                params![task_id],
            )
            .unwrap();
            let cl = c.last_insert_rowid();
            c.execute("INSERT INTO todo (position, name, done, checklist_id) VALUES (0, 'first', 1, ?)", params![cl])
                .unwrap();

            // Tag + member links.
            c.execute(
                "INSERT INTO card_tag (card_id, tag_id, deleted) VALUES (?, ?, 0)",
                params![task_id, tag_id],
            )
            .unwrap();
            c.execute(
                "INSERT INTO card_member (card_id, member_id) VALUES (?, ?)",
                params![task_id, member_id],
            )
            .unwrap();

            Ok::<(i64, i64, i64, i64), rusqlite::Error>((board_id, list_a, list_b, task_id))
        })
        .unwrap()
    }

    /// Creates a board plus one list in `dbh`; returns `(board_id, list_id)`.
    fn new_board_with_list(dbh: &db::AppDb, name: &str) -> (i64, i64) {
        dbh.with_conn(|c| {
            c.execute("INSERT INTO board (position, name) VALUES (0, ?)", params![name]).unwrap();
            let board_id = c.last_insert_rowid();
            c.execute(
                "INSERT INTO list (board_id, position, name) VALUES (?, 0, 'Target')",
                params![board_id],
            )
            .unwrap();
            Ok::<(i64, i64), rusqlite::Error>((board_id, c.last_insert_rowid()))
        })
        .unwrap()
    }

    #[test]
    fn move_task_copies_related_rows_and_removes_source() {
        let src_db = open_db();
        let dst_db = open_db();
        let (_b, _la, _lb, task_id) = seed(&src_db);
        let (_dst_board, dst_list) = new_board_with_list(&dst_db, "Dst");

        // Timestamps and version stamps that must survive the move.
        src_db.with_conn(|c| {
            c.execute(
                "UPDATE card SET added_datetime = '2026-01-05T10:00:00Z', addedInVersion = 'v1', \
                 edited_datetime = '2026-01-06T11:30:00Z', editedInVersion = 'v2', \
                 released_datetime = '2026-01-07T09:00:00Z' WHERE id = ?",
                params![task_id],
            )
            .map(|_| ())
        })
        .unwrap();

        // Scope the raw connection guards so they are dropped before the with_conn assertions below.
        let new_id = {
            let s = src_db.conn();
            let mut d = dst_db.conn();
            move_task(&s, task_id, &mut d, dst_list).unwrap()
        };

        // Source card is gone.
        assert_eq!(src_db.with_conn(|c| c.query_row("SELECT COUNT(*) FROM card", [], |r| r.get::<_, i64>(0))).unwrap(), 0);

        // Destination card landed in the target list with its fields intact.
        let (name, author_id, cover): (String, Option<i64>, Option<i64>) = dst_db
            .with_conn(|c| {
                c.query_row(
                    "SELECT name, author_id, coverAttachmentId FROM card WHERE id = ?",
                    params![new_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
            })
            .unwrap();
        assert_eq!(name, "Card one");
        assert!(author_id.is_some() && cover.is_some());

        // Added/edited/released timestamps and version stamps survived the move.
        let (added_dt, added_v, edited_dt, edited_v, released_dt): (String, String, String, String, String) = dst_db
            .with_conn(|c| {
                c.query_row(
                    "SELECT added_datetime, addedInVersion, edited_datetime, editedInVersion, released_datetime \
                     FROM card WHERE id = ?",
                    params![new_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
            })
            .unwrap();
        assert_eq!(added_dt, "2026-01-05T10:00:00Z");
        assert_eq!(added_v, "v1");
        assert_eq!(edited_dt, "2026-01-06T11:30:00Z");
        assert_eq!(edited_v, "v2");
        assert_eq!(released_dt, "2026-01-07T09:00:00Z");

        // Comment survived with its attachment and remapped author.
        let (msg, att_count): (String, i64) = dst_db
            .with_conn(|c| {
                c.query_row(
                    "SELECT cm.message, COUNT(ca.attachment_id) FROM comment AS cm \
                     LEFT JOIN comment_attachment AS ca ON ca.comment_id = cm.id \
                     WHERE cm.card_id = ? GROUP BY cm.id",
                    params![new_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
            })
            .unwrap();
        assert_eq!(msg, "hello");
        assert_eq!(att_count, 1);

        // Cover BLOB was copied byte-for-byte.
        let blob: Vec<u8> = dst_db
            .with_conn(|c| {
                c.query_row(
                    "SELECT a.file FROM attachment AS a JOIN card_attachment AS ca ON ca.attachment_id = a.id \
                     WHERE ca.card_id = ? AND a.id = (SELECT coverAttachmentId FROM card WHERE id = ?)",
                    params![new_id, new_id],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(blob, vec![0x89, 0x50, 0x4e, 0x47]);

        // Checklist/todo survived.
        let todo_count: i64 = dst_db
            .with_conn(|c| c.query_row("SELECT COUNT(*) FROM todo", [], |r| r.get(0)))
            .unwrap();
        assert_eq!(todo_count, 1);

        // Tag was created on the destination board and relinked.
        let tag_name: String = dst_db
            .with_conn(|c| {
                c.query_row(
                    "SELECT t.name FROM card_tag AS ct JOIN tag AS t ON t.id = ct.tag_id WHERE ct.card_id = ?",
                    params![new_id],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(tag_name, "bug");

        // Member was remapped by name and relinked.
        let member_name: String = dst_db
            .with_conn(|c| {
                c.query_row("SELECT m.name FROM card_member AS cm JOIN member AS m ON m.id = cm.member_id \
                             WHERE cm.card_id = ?",
                    params![new_id],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(member_name, "Alice");
    }

    #[test]
    fn move_list_moves_all_cards_into_new_list() {
        let src_db = open_db();
        let dst_db = open_db();
        let (_b, list_a, _lb, _task_id) = seed(&src_db);
        // A second card in the same source list.
        let _second: i64 = src_db
            .with_conn(|c| {
                c.execute(
                    "INSERT INTO card (list_id, position, name) VALUES (?, 1, 'Card two')",
                    params![list_a],
                )
                .unwrap();
                Ok::<i64, rusqlite::Error>(c.last_insert_rowid())
            })
            .unwrap();
        let (dst_board, _dl) = new_board_with_list(&dst_db, "Dst");

        // Scope the raw connection guards so they are dropped before the with_conn assertions below.
        let new_list = {
            let s = src_db.conn();
            let mut d = dst_db.conn();
            move_list(&s, list_a, &mut d, dst_board).unwrap()
        };

        // Source: the list is gone and its cards with it.
        assert_eq!(
            src_db.with_conn(|c| c.query_row("SELECT COUNT(*) FROM list WHERE id = ?", params![list_a], |r| r.get::<_, i64>(0))).unwrap(),
            0
        );
        assert_eq!(src_db.with_conn(|c| c.query_row("SELECT COUNT(*) FROM card", [], |r| r.get::<_, i64>(0))).unwrap(), 0);

        // Destination: a new list with the same name on the target board, holding both cards.
        let (lname, count): (String, i64) = dst_db
            .with_conn(|c| {
                c.query_row(
                    "SELECT l.name, COUNT(cd.id) FROM list AS l LEFT JOIN card AS cd ON cd.list_id = l.id \
                     WHERE l.id = ? GROUP BY l.id",
                    params![new_list],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
            })
            .unwrap();
        assert_eq!(lname, "A");
        assert_eq!(count, 2);
    }

    #[test]
    fn copy_list_duplicates_cards_after_the_original_and_keeps_tags() {
        let db = open_db();
        let (board_id, list_a, list_b, task_id) = seed(&db);
        let new_list = db.with_conn(|c| copy_list(c, list_a, None)).unwrap();

        db.with_conn(|c| {
            // Source untouched; copy named "(copy)" and slotted right after A, B pushed down.
            let pos = |id: i64| c.query_row("SELECT position FROM list WHERE id = ?", params![id], |r| r.get::<_, i64>(0)).unwrap();
            assert_eq!(c.query_row("SELECT name FROM list WHERE id = ?", params![new_list], |r| r.get::<_, String>(0)).unwrap(), "A (copy)");
            assert_eq!((pos(list_a), pos(new_list), pos(list_b)), (0, 1, 2));
            assert_eq!(c.query_row("SELECT COUNT(*) FROM card WHERE id = ?", params![task_id], |r| r.get::<_, i64>(0)).unwrap(), 1);
            let copy: i64 = c.query_row("SELECT id FROM card WHERE list_id = ?", params![new_list], |r| r.get(0)).unwrap();
            assert_ne!(copy, task_id);
            // Same board: the copied card reuses the existing tag instead of creating a duplicate.
            assert_eq!(c.query_row("SELECT COUNT(*) FROM tag WHERE board_id = ?", params![board_id], |r| r.get::<_, i64>(0)).unwrap(), 1);
            assert_eq!(c.query_row("SELECT COUNT(*) FROM card_tag WHERE card_id = ?", params![copy], |r| r.get::<_, i64>(0)).unwrap(), 1);
            // Related rows came along; members are not duplicated workspace-wide.
            assert_eq!(c.query_row("SELECT COUNT(*) FROM checklist WHERE card_id = ?", params![copy], |r| r.get::<_, i64>(0)).unwrap(), 1);
            assert_eq!(c.query_row("SELECT COUNT(*) FROM comment WHERE card_id = ?", params![copy], |r| r.get::<_, i64>(0)).unwrap(), 1);
            assert_eq!(c.query_row("SELECT COUNT(*) FROM member", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
            Ok::<(), rusqlite::Error>(())
        })
        .unwrap();
    }

    #[test]
    fn copy_board_keeps_the_original_and_remaps_rules() {
        let db = open_db();
        let (board_id, _la, list_b, _task_id) = seed(&db);
        db.with_conn(|c| c.execute("UPDATE board SET moveCardOnMarkDone = 1, moveCardOnMarkDoneToListId = ? WHERE id = ?", params![list_b, board_id]).map(|_| ())).unwrap();
        let new_board = db.with_conn(|c| copy_board(c, board_id)).unwrap();

        db.with_conn(|c| {
            assert_eq!(c.query_row("SELECT COUNT(*) FROM board", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
            assert_eq!(c.query_row("SELECT name FROM board WHERE id = ?", params![new_board], |r| r.get::<_, String>(0)).unwrap(), "Src (copy)");
            let (lists, cards, tags): (i64, i64, i64) = c.query_row(
                "SELECT (SELECT COUNT(*) FROM list WHERE board_id = ?1),                         (SELECT COUNT(*) FROM card WHERE list_id IN (SELECT id FROM list WHERE board_id = ?1)),                         (SELECT COUNT(*) FROM tag WHERE board_id = ?1)",
                params![new_board],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            ).unwrap();
            assert_eq!((lists, cards, tags), (2, 1, 1));
            let rule_list: i64 = c.query_row("SELECT moveCardOnMarkDoneToListId FROM board WHERE id = ?", params![new_board], |r| r.get(0)).unwrap();
            assert_ne!(rule_list, list_b, "rule points at the copied list, not the original");
            assert_eq!(c.query_row("SELECT board_id FROM list WHERE id = ?", params![rule_list], |r| r.get::<_, i64>(0)).unwrap(), new_board);
            // Original board still intact.
            assert_eq!(c.query_row("SELECT COUNT(*) FROM list WHERE board_id = ?", params![board_id], |r| r.get::<_, i64>(0)).unwrap(), 2);
            Ok::<(), rusqlite::Error>(())
        })
        .unwrap();
    }

    #[test]
    fn move_board_recreates_structure_and_removes_source() {
        let src_db = open_db();
        let dst_db = open_db();
        let (board_id, _la, list_b, _task_id) = seed(&src_db);
        // Enable the Done workflow rule pointing at list B.
        src_db.with_conn(|c| {
            c.execute(
                "UPDATE board SET moveCardOnMarkDone = 1, moveCardOnMarkDoneToListId = ? WHERE id = ?",
                params![list_b, board_id],
            )
            .map(|_| ())
        })
        .unwrap();
        // The destination already has one board so the new one must append.
        let (_existing, _l) = new_board_with_list(&dst_db, "Existing");

        // Scope the raw connection guards so they are dropped before the with_conn assertions below.
        let new_board = {
            let s = src_db.conn();
            let mut d = dst_db.conn();
            move_board(&s, board_id, &mut d).unwrap()
        };

        // Source: the board is gone (cascade removed lists/cards/tags too).
        assert_eq!(src_db.with_conn(|c| c.query_row("SELECT COUNT(*) FROM board", [], |r| r.get::<_, i64>(0))).unwrap(), 0);
        assert_eq!(src_db.with_conn(|c| c.query_row("SELECT COUNT(*) FROM card", [], |r| r.get::<_, i64>(0))).unwrap(), 0);

        // Destination: the new board has both lists and its card.
        let (lists, cards): (i64, i64) = dst_db
            .with_conn(|c| {
                c.query_row(
                    "SELECT COUNT(*), (SELECT COUNT(*) FROM card WHERE list_id IN \
                     (SELECT id FROM list WHERE board_id = ?)) \
                     FROM list WHERE board_id = ?",
                    params![new_board, new_board],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
            })
            .unwrap();
        assert_eq!(lists, 2);
        assert_eq!(cards, 1);

        // The Done rule survived with its target remapped to the copied list.
        let (rule_on, rule_list): (i64, Option<i64>) = dst_db
            .with_conn(|c| {
                c.query_row(
                    "SELECT moveCardOnMarkDone, moveCardOnMarkDoneToListId FROM board WHERE id = ?",
                    params![new_board],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
            })
            .unwrap();
        assert_eq!(rule_on, 1);
        let rule_list_name: String = dst_db
            .with_conn(|c| c.query_row("SELECT name FROM list WHERE id = ?", params![rule_list.unwrap()], |r| r.get(0)))
            .unwrap();
        assert_eq!(rule_list_name, "B");

        // The new board is appended after the existing one.
        let pos: i64 = dst_db
            .with_conn(|c| c.query_row("SELECT position FROM board WHERE id = ?", params![new_board], |r| r.get(0)))
            .unwrap();
        assert_eq!(pos, 1);

        // The moved card kept its comment.
        let comments: i64 = dst_db
            .with_conn(|c| {
                c.query_row(
                    "SELECT COUNT(*) FROM comment WHERE card_id IN (SELECT id FROM card \
                     WHERE list_id IN (SELECT id FROM list WHERE board_id = ?))",
                    params![new_board],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(comments, 1);
    }

    /// Links between cards that move together survive (remapped); links to a card left behind are dropped.
    #[test]
    fn board_copy_remaps_internal_links() {
        use crate::links::{add_task_link, all_links, TaskLinkKind};
        let src_db = open_db();
        let dst_db = open_db();
        let (board, list) = new_board_with_list(&src_db, "Src");
        let (_other_board, other_list) = new_board_with_list(&src_db, "Other");
        let (a, b, outside) = src_db.with_conn(|c| {
            let a = mutate::add_task(c, list, "A").unwrap();
            let b = mutate::add_task(c, list, "B").unwrap();
            let outside = mutate::add_task(c, other_list, "Outside").unwrap();
            add_task_link(c, a, b, TaskLinkKind::Blocks).unwrap();
            add_task_link(c, b, a, TaskLinkKind::Related).unwrap();
            add_task_link(c, a, outside, TaskLinkKind::Parent).unwrap();
            (a, b, outside)
        });
        assert_eq!(src_db.with_conn(|c| crate::links::links_leaving(c, &[a, b])).unwrap(), 1);
        let _ = outside;
        {
            let s = src_db.conn();
            let mut d = dst_db.conn();
            move_board(&s, board, &mut d).unwrap();
        }
        let names = |id: i64| dst_db.with_conn(|c| c.query_row("SELECT name FROM card WHERE id = ?", params![id], |r| r.get::<_, String>(0))).unwrap();
        let links = dst_db.with_conn(|c| all_links(c)).unwrap();
        let mut seen: Vec<(String, String, TaskLinkKind)> = links.iter().map(|(f, t, k)| (names(*f), names(*t), *k)).collect();
        seen.sort_by_key(|(f, t, k)| (f.clone(), t.clone(), k.as_str()));
        assert_eq!(seen, vec![("A".into(), "B".into(), TaskLinkKind::Blocks), ("A".into(), "B".into(), TaskLinkKind::Related)]);
    }

    #[test]
    fn list_move_drops_external_links() {
        use crate::links::{add_task_link, all_links, TaskLinkKind};
        let src_db = open_db();
        let dst_db = open_db();
        let (_board, list) = new_board_with_list(&src_db, "Src");
        let (_b2, stay_list) = new_board_with_list(&src_db, "Stay");
        let (_db_board, dst_board) = {
            let (b, _) = new_board_with_list(&dst_db, "Dst");
            ((), b)
        };
        src_db.with_conn(|c| {
            let a = mutate::add_task(c, list, "A").unwrap();
            let b = mutate::add_task(c, list, "B").unwrap();
            let stay = mutate::add_task(c, stay_list, "Stay").unwrap();
            add_task_link(c, a, b, TaskLinkKind::Parent).unwrap();
            add_task_link(c, stay, a, TaskLinkKind::Blocks).unwrap();
        });
        {
            let s = src_db.conn();
            let mut d = dst_db.conn();
            move_list(&s, list, &mut d, dst_board).unwrap();
        }
        let dst_links = dst_db.with_conn(|c| all_links(c)).unwrap();
        assert_eq!(dst_links.len(), 1);
        assert_eq!(dst_links[0].2, TaskLinkKind::Parent);
        assert!(src_db.with_conn(|c| all_links(c)).unwrap().is_empty(), "source links go with the deleted cards");
    }

    #[test]
    fn same_workspace_list_copy_copies_internal_links() {
        use crate::links::{add_task_link, all_links, TaskLinkKind};
        let dbh = open_db();
        let (board, list) = new_board_with_list(&dbh, "Src");
        dbh.with_conn(|c| {
            let a = mutate::add_task(c, list, "A").unwrap();
            let b = mutate::add_task(c, list, "B").unwrap();
            add_task_link(c, a, b, TaskLinkKind::Blocks).unwrap();
        });
        dbh.with_conn(|c| copy_list(c, list, Some(board))).unwrap();
        assert_eq!(dbh.with_conn(|c| all_links(c)).unwrap().len(), 2);
    }
}
