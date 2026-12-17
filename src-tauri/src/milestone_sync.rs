//! Keeps a milestone's done flag in step with the tasks linked to it (task #355).
//!
//! A milestone counts as delivered once every task linked to it is done, so the
//! Milestones view marks it done on its own as soon as the last linked task is
//! completed. When an open task is linked to a done milestone, or a linked task
//! is reopened, the milestone is open again. A milestone the user marks done by
//! hand while tasks are still open stays done until one of its tasks changes.
//!
//! Every mutation that changes a task's done state or its milestone links calls
//! [`sync_card_milestones`] (or [`sync_milestone`] for links that just went
//! away), whichever client made the change: desktop, browser, API, CLI or MCP.

use crate::sql::{params, Connection, Error};

/// Linked live tasks of `milestone_id`: (all, done).
fn linked_counts(conn: &Connection, milestone_id: i64) -> Result<(i64, i64), Error> {
    conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(c.done), 0) FROM card_milestone cm \
         JOIN card c ON c.id = cm.card_id AND c.deleted = 0 WHERE cm.milestone_id = ?",
        params![milestone_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
}

/// The done flag a milestone should have, or `None` to leave it as it is.
/// `reopen` says the triggering change left an open task linked to it.
pub fn wanted_done(currently_done: bool, linked: i64, linked_done: i64, reopen: bool) -> Option<bool> {
    if linked > 0 && linked_done == linked && !currently_done {
        Some(true)
    } else if reopen && currently_done && linked_done < linked {
        Some(false)
    } else {
        None
    }
}

/// Re-evaluates one milestone. Returns its new done flag when it changed.
pub fn sync_milestone(conn: &Connection, milestone_id: i64, reopen: bool) -> Result<Option<bool>, Error> {
    let done: Option<i64> = match conn.query_row(
        "SELECT done FROM milestone WHERE id = ?",
        params![milestone_id],
        |r| r.get::<_, i64>(0),
    ) {
        Ok(v) => Some(v),
        Err(Error::QueryReturnedNoRows) => None,
        Err(e) => return Err(e),
    };
    let Some(done) = done else { return Ok(None) };
    let (linked, linked_done) = linked_counts(conn, milestone_id)?;
    let Some(next) = wanted_done(done != 0, linked, linked_done, reopen) else {
        return Ok(None);
    };
    conn.execute(
        "UPDATE milestone SET done = ? WHERE id = ?",
        params![next as i64, milestone_id],
    )?;
    Ok(Some(next))
}

/// Milestone ids linked to `card_id`.
pub fn card_milestone_ids(conn: &Connection, card_id: i64) -> Result<Vec<i64>, Error> {
    let mut st = conn.prepare("SELECT milestone_id FROM card_milestone WHERE card_id = ? ORDER BY milestone_id")?;
    let rows = st.query_map(params![card_id], |r| r.get::<_, i64>(0))?;
    rows.collect()
}

/// Re-evaluates every milestone linked to `card_id` after its done state or
/// links changed. An open card reopens a done milestone; a done card can only
/// complete one.
pub fn sync_card_milestones(conn: &Connection, card_id: i64) -> Result<(), Error> {
    let card_done: Option<i64> = match conn.query_row(
        "SELECT done FROM card WHERE id = ? AND deleted = 0",
        params![card_id],
        |r| r.get::<_, i64>(0),
    ) {
        Ok(v) => Some(v),
        Err(Error::QueryReturnedNoRows) => None,
        Err(e) => return Err(e),
    };
    let Some(card_done) = card_done else { return Ok(()) };
    for milestone_id in card_milestone_ids(conn, card_id)? {
        sync_milestone(conn, milestone_id, card_done == 0)?;
    }
    Ok(())
}

/// The `workspace_setting` row that says [`complete_delivered_once`] has run here.
pub(crate) const RECONCILED_KEY: &str = "milestone_auto_done_v1";

/// Marks done, once per workspace, every open milestone whose linked tasks are
/// all done already: workspaces from before auto-completion would otherwise keep
/// delivered milestones open until one of their tasks changes. Later opens leave
/// milestone flags alone, so a milestone the user reopens by hand stays open.
///
/// Several clients can open one workspace at the same moment (the desktop app and
/// its local API on a file; other desktops and the Unity app on PostgreSQL), so
/// the marker is written first, in the same transaction as the update. Its key is
/// the table's primary key: exactly one client inserts it, the others wait for
/// that transaction and then insert nothing. If the winner fails, its marker is
/// rolled back with it and the next client to open the workspace takes over.
pub fn complete_delivered_once(conn: &mut Connection) -> Result<usize, Error> {
    // Every later open stops here, without writing.
    let marker: i64 = conn.query_row(
        "SELECT COUNT(*) FROM workspace_setting WHERE key = ?",
        [RECONCILED_KEY],
        |r| r.get(0),
    )?;
    if marker > 0 {
        return Ok(0);
    }
    let tx = conn.transaction()?;
    let claimed = tx.execute(
        "INSERT INTO workspace_setting (key, value) VALUES (?, '1') ON CONFLICT DO NOTHING",
        [RECONCILED_KEY],
    )?;
    if claimed == 0 {
        // Another client ran it between the check above and the insert.
        return Ok(0);
    }
    let changed = tx.execute(
        "UPDATE milestone SET done = 1 WHERE done = 0 AND id IN ( \
            SELECT cm.milestone_id FROM card_milestone cm \
            JOIN card c ON c.id = cm.card_id AND c.deleted = 0 \
            GROUP BY cm.milestone_id HAVING COUNT(*) > 0 AND SUM(c.done) = COUNT(*))",
        [],
    )?;
    tx.commit()?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::wanted_done;

    #[test]
    fn completes_once_every_linked_task_is_done() {
        assert_eq!(wanted_done(false, 3, 3, false), Some(true));
        assert_eq!(wanted_done(false, 3, 2, false), None);
        assert_eq!(wanted_done(false, 0, 0, false), None, "a milestone without tasks is never auto-completed");
    }

    #[test]
    fn reopens_only_for_an_open_task_change() {
        assert_eq!(wanted_done(true, 3, 2, true), Some(false));
        assert_eq!(wanted_done(true, 3, 2, false), None, "a hand-marked milestone stays done otherwise");
        assert_eq!(wanted_done(true, 3, 3, true), None);
    }
}
