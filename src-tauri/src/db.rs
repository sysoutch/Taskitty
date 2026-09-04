//! SQLite persistence layer.

use chrono::{SecondsFormat, Utc};
pub use crate::schema::SCHEMA;
use rusqlite::Connection;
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
        let conn = Connection::open(path)?;
        // The desktop app and the optional local API may legitimately open the
        // same workspace. Wait briefly for a writer instead of immediately
        // failing a request with SQLite's "database is locked" error.
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { path: path.to_path_buf(), conn: Mutex::new(conn) })
    }

    /// Runs `f` with the connection locked (mutable, so operations may start a
    /// transaction).
    pub fn with_conn<R>(&self, f: impl FnOnce(&mut Connection) -> R) -> R {
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut conn)
    }
}

/// Current UTC time in the ISO-8601 format used across Taskitty
/// (`yyyy-MM-ddTHH:mm:ss.fffZ`).
pub fn now_utc() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}
