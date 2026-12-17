//! SQLite persistence layer.

use chrono::{SecondsFormat, Utc};
pub use crate::schema::SCHEMA;

/// The `card_link` line of [`SCHEMA`], for PostgreSQL workspaces created before it existed.
fn card_link_table() -> &'static str {
    SCHEMA.lines().find(|l| l.contains("TABLE IF NOT EXISTS card_link ")).expect("card_link is in SCHEMA")
}
use crate::sql::{params, Connection};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// Application database handle shared through Tauri's state.
pub struct AppDb {
    /// Where the database file lives (also reports the active workspace).
    pub path: PathBuf,
    conn: Mutex<Connection>,
}

impl AppDb {
    /// Opens (creating if necessary) the database at `path` and makes sure the
    /// Taskitty schema exists. Foreign key enforcement is turned on so the
    /// cascade rules in the DDL behave like they do for Unity.
    pub fn open(path: &Path) -> Result<Self, rusqlite::Error> {
        let reference = path.to_string_lossy();
        if crate::sql::is_postgres_url(&reference) {
            let password = crate::pg_workspace::load_password(&reference).map_err(open_error)?;
            return Self::open_postgres(&reference, password.as_deref()).map_err(open_error);
        }
        let conn = rusqlite::Connection::open(path)?;
        // The desktop app and the optional local API may legitimately open the
        // same workspace. Wait briefly for a writer instead of immediately
        // failing a request with SQLite's "database is locked" error.
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        let mut conn = Connection::Sqlite(conn);
        conn.execute_batch(SCHEMA)?;
        migrate_board_position(&conn)?;
        migrate_card_attachments(&conn)?;
        migrate_board_auto_assign_tags(&conn)?;
        migrate_board_color_cards_by_first_tag(&conn)?;
        migrate_mindmap_thought_layout(&conn)?;
        crate::mutate::repair_cross_board_tags(&conn)?;
        // Links whose cards vanished without a cascade (snapshot edits by taskitty-server).
        crate::links::remove_orphan_links(&conn)?;
        crate::links::ensure_link_indexes(&conn)?;
        // Milestones whose tasks were all done before auto-completion existed (task #355).
        crate::milestone_sync::complete_delivered_once(&mut conn)?;
        // Existing workspaces keep their saved value; new ones start at 0.1.0.
        conn.execute("INSERT INTO workspace_setting (key, value) VALUES ('version', '0.1.0') ON CONFLICT DO NOTHING", [])?;
        // The workspace description (task 283) lives in the same workspace-owned
        // table, so it travels with the database file. Empty means "not written yet".
        conn.execute("INSERT INTO workspace_setting (key, value) VALUES ('description', '') ON CONFLICT DO NOTHING", [])?;
        Ok(Self { path: path.to_path_buf(), conn: Mutex::new(conn) })
    }

    /// Opens a PostgreSQL workspace, creating its tables on first use. `url`
    /// carries no password (it is what the workspace registry stores), and also
    /// serves as the workspace's `path`. The tables come straight from the current
    /// SQLite schema, so a PostgreSQL workspace never needs the file migrations.
    /// The repairs `open` runs on a local file are not run here either: PostgreSQL
    /// enforces the foreign keys for every client, so a link's card cannot vanish
    /// under it, and the cross-board tag repair takes several statements per card,
    /// which clients opening the workspace at the same moment could interleave.
    pub fn open_postgres(url: &str, password: Option<&str>) -> Result<Self, String> {
        let mut conn = Connection::Postgres(crate::sql::PostgresConnection::connect(url, password)?);
        let exists: bool = conn
            .query_row("SELECT to_regclass('board') IS NOT NULL", [], |r| r.get(0))
            .map_err(|e| format!("cannot read the PostgreSQL workspace: {e}"))?;
        if !exists {
            conn.execute_batch(&crate::sql::postgres_schema(SCHEMA))
                .map_err(|e| format!("cannot create the PostgreSQL workspace: {e}"))?;
        } else {
            // Tables added after a PostgreSQL workspace was created (task links, #341).
            let has_links: bool = conn
                .query_row("SELECT to_regclass('card_link') IS NOT NULL", [], |r| r.get(0))
                .map_err(|e| format!("cannot read the PostgreSQL workspace: {e}"))?;
            if !has_links {
                conn.execute_batch(&crate::sql::postgres_schema(card_link_table()))
                    .map_err(|e| format!("cannot add task links to the PostgreSQL workspace: {e}"))?;
            }
        }
        crate::links::ensure_link_indexes(&conn).map_err(|e| format!("cannot index task links: {e}"))?;
        // Milestones whose tasks were all done before auto-completion existed (task #355).
        // A shared workspace is opened by several clients; only one of them runs this.
        crate::milestone_sync::complete_delivered_once(&mut conn)
            .map_err(|e| format!("cannot bring the milestones up to date: {e}"))?;
        for setting in ["INSERT INTO workspace_setting (key, value) VALUES ('version', '0.1.0') ON CONFLICT DO NOTHING",
            "INSERT INTO workspace_setting (key, value) VALUES ('description', '') ON CONFLICT DO NOTHING"] {
            conn.execute(setting, []).map_err(|e| e.to_string())?;
        }
        Ok(Self { path: PathBuf::from(url), conn: Mutex::new(conn) })
    }

    /// Runs `f` with the connection locked (mutable, so operations may start a
    /// transaction).
    pub fn with_conn<R>(&self, f: impl FnOnce(&mut Connection) -> R) -> R {
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut conn)
    }

    /// Locks the underlying connection for callers that need raw access to two
    /// databases at once (cross-workspace moves). Prefer [`with_conn`] when a
    /// single database is enough.
    pub fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn open_error(message: String) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::other(message)))
}

/// Additive schema evolution for sidebar board reordering: workspaces created
/// before `board.position` existed get the column added and backfilled from
/// their current rowid order, so existing boards keep their layout. No-op when
/// the column is already present (fresh databases create it via SCHEMA).
fn migrate_board_position(conn: &Connection) -> Result<(), rusqlite::Error> {
    let has_position: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_table_info('board') WHERE name = 'position'", [], |r| r.get(0))?;
    if has_position > 0 {
        return Ok(());
    }
    conn.execute_batch("ALTER TABLE board ADD COLUMN position INTEGER DEFAULT 0")?;
    let ids: Vec<i64> = {
        let mut st = conn.prepare("SELECT id FROM board WHERE deleted = 0 ORDER BY rowid")?;
        let rows = st.query_map([], |r| r.get(0))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for (pos, id) in ids.into_iter().enumerate() {
        conn.execute("UPDATE board SET position = ? WHERE id = ?", params![pos as i64, id])?;
    }
    Ok(())
}

/// Additive schema evolution for multi-attachment cards: workspaces created
/// before `card_attachment` had its own row id carry the Unity DDL where
/// `card_id` is the primary key (one link per card). SQLite cannot change a
/// primary key in place, so the table is rebuilt — new shape from SCHEMA, rows
/// copied over, old table dropped. No-op when the `id` column already exists
/// (fresh databases create it via SCHEMA).
fn migrate_card_attachments(conn: &Connection) -> Result<(), rusqlite::Error> {
    let has_id: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_table_info('card_attachment') WHERE name = 'id'", [], |r| r.get(0))?;
    if has_id > 0 {
        return Ok(());
    }
    conn.execute_batch(
        "BEGIN;
         CREATE TABLE card_attachment_new (id INTEGER PRIMARY KEY AUTOINCREMENT, card_id INTEGER NOT NULL, attachment_id INTEGER, FOREIGN KEY(card_id) REFERENCES card(id) ON DELETE CASCADE, FOREIGN KEY(attachment_id) REFERENCES attachment(id) ON DELETE SET NULL);
         INSERT INTO card_attachment_new (card_id, attachment_id) SELECT card_id, attachment_id FROM card_attachment;
         DROP TABLE card_attachment;
         ALTER TABLE card_attachment_new RENAME TO card_attachment;
         COMMIT;",
    )?;
    Ok(())
}

/// Additive schema evolution for auto tag assignment: workspaces created before
/// `board.autoAssignSuggestedTags` existed get the column added with its default
/// of 1 (enabled), matching fresh databases. No-op when the column is already
/// present.
fn migrate_board_auto_assign_tags(conn: &Connection) -> Result<(), rusqlite::Error> {
    let has_column: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_table_info('board') WHERE name = 'autoAssignSuggestedTags'", [], |r| r.get(0))?;
    if has_column > 0 {
        return Ok(());
    }
    conn.execute_batch("ALTER TABLE board ADD COLUMN autoAssignSuggestedTags BOOLEAN DEFAULT 1")?;
    Ok(())
}

/// Additive schema evolution for card coloring by tag (card 191): workspaces
/// created before `board.colorCardsByFirstTag` existed get the column added
/// with its default of 0 (off), matching fresh databases. No-op when the
/// column is already present.
fn migrate_board_color_cards_by_first_tag(conn: &Connection) -> Result<(), rusqlite::Error> {
    let has_column: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_table_info('board') WHERE name = 'colorCardsByFirstTag'", [], |r| r.get(0))?;
    if has_column > 0 {
        return Ok(());
    }
    conn.execute_batch("ALTER TABLE board ADD COLUMN colorCardsByFirstTag BOOLEAN DEFAULT 0")?;
    Ok(())
}

fn migrate_mindmap_thought_layout(conn: &Connection) -> Result<(), rusqlite::Error> {
    let has_x: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('mindmap_thought') WHERE name = 'x'", [], |r| r.get(0))?;
    if has_x > 0 { return Ok(()); }
    conn.execute_batch("ALTER TABLE mindmap_thought ADD COLUMN parent_id INTEGER; ALTER TABLE mindmap_thought ADD COLUMN x REAL NOT NULL DEFAULT 0; ALTER TABLE mindmap_thought ADD COLUMN y REAL NOT NULL DEFAULT 0;")?;
    let ids: Vec<i64> = {
        let mut st = conn.prepare("SELECT id FROM mindmap_thought ORDER BY rowid ASC")?;
        let rows = st.query_map([], |r| r.get(0))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for (index, id) in ids.into_iter().enumerate() {
        conn.execute("UPDATE mindmap_thought SET x = ?, y = ? WHERE id = ?", params![72.0 + (index % 3) as f64 * 270.0, 110.0 + (index / 3) as f64 * 190.0, id])?;
    }
    Ok(())
}

/// Current UTC time in the ISO-8601 format used across Taskitty
/// (`yyyy-MM-ddTHH:mm:ss.fffZ`).
pub fn now_utc() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}
