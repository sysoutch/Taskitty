//! PostgreSQL workspaces: connection references, their passwords, and copying a
//! SQLite workspace into a new PostgreSQL database.
//!
//! A workspace reference is a URL without its password, so it can sit in the
//! workspace registry and in `taskitty.json`. The password lives in the OS
//! credential vault, keyed by that URL, and enters process memory only to
//! connect.

use crate::db::AppDb;
use crate::sql::{Connection, Value};
use keyring::Entry;
use reqwest::Url;
use serde::Serialize;
use std::path::Path;

const KEYRING_SERVICE: &str = "Taskitty PostgreSQL";

/// Tables in dependency order, so each row's parents are already in place.
/// Anything newer is appended and reported if a foreign key rejects it.
const COPY_ORDER: &[&str] = &[
    "board", "list", "member", "milestonecategory", "milestone", "attachment", "card", "card_attachment",
    "card_milestone", "card_member", "board_member", "importedtask", "tag", "card_tag", "checklist", "todo",
    "comment", "comment_attachment", "note", "note_attachment", "mindmap_thought", "flow_chart", "card_link", "workspace_setting",
];

/// What a copy moved, for the user and the workspace log.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyReport {
    pub tables: usize,
    pub rows: u64,
}

/// Splits a connection URL into the password-free reference and its password.
/// Only `postgres://` URLs are accepted, and a password passed as a query
/// parameter is treated the same way so it can never reach the registry.
pub fn split_password(url: &str) -> Result<(String, Option<String>), String> {
    let mut parsed = Url::parse(url.trim()).map_err(|_| "Enter a URL like postgres://user@host:5432/taskitty.".to_string())?;
    if !matches!(parsed.scheme(), "postgres" | "postgresql") || parsed.host_str().is_none() {
        return Err("Enter a URL like postgres://user@host:5432/taskitty.".into());
    }
    if parsed.path().len() <= 1 {
        return Err("The URL must name a database, like postgres://user@host:5432/taskitty.".into());
    }
    if parsed.username().is_empty() {
        return Err("The URL must name a user, like postgres://user@host:5432/taskitty.".into());
    }
    let decode = |value: &str| percent_decode(value);
    let mut password = parsed.password().map(decode);
    let _ = parsed.set_password(None);
    let kept: Vec<(String, String)> = parsed
        .query_pairs()
        .filter_map(|(key, value)| {
            if key.eq_ignore_ascii_case("password") {
                password = Some(value.into_owned());
                None
            } else {
                Some((key.into_owned(), value.into_owned()))
            }
        })
        .collect();
    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        parsed.query_pairs_mut().clear().extend_pairs(&kept);
    }
    Ok((parsed.to_string(), password))
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = (bytes[index] == b'%').then(|| value.get(index + 1..index + 3)).flatten();
        match hex.and_then(|digits| u8::from_str_radix(digits, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                index += 3;
            }
            None => {
                out.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A readable workspace name: the database name.
pub fn database_name(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.path().trim_start_matches('/').split('/').next().map(str::to_string))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "PostgreSQL".to_string())
}

fn entry(url: &str) -> Result<Entry, String> {
    Entry::new(KEYRING_SERVICE, url).map_err(|error| format!("OS credential store is unavailable: {error}"))
}

pub fn save_password(url: &str, password: &str) -> Result<(), String> {
    entry(url)?.set_password(password).map_err(|error| format!("could not save the database password: {error}"))
}

pub fn load_password(url: &str) -> Result<Option<String>, String> {
    match entry(url)?.get_password() {
        Ok(password) => Ok(Some(password)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(format!("could not read the database password: {error}")),
    }
}

/// Removes a saved password when its workspace is forgotten.
pub fn forget_password(url: &str) {
    if let Ok(entry) = entry(url) {
        let _ = entry.delete_credential();
    }
}

fn source_tables(source: &Connection) -> Result<Vec<String>, String> {
    let mut statement = source
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .map_err(|error| error.to_string())?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0)).map_err(|error| error.to_string())?;
    let names = rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?;
    let rank = |name: &str| COPY_ORDER.iter().position(|known| known.eq_ignore_ascii_case(name)).unwrap_or(COPY_ORDER.len());
    let mut names: Vec<String> = names;
    names.sort_by_key(|name| rank(name));
    Ok(names)
}

/// Column names and declared types of a source table.
fn columns(source: &Connection, table: &str) -> Result<Vec<(String, String)>, String> {
    let mut statement = source.prepare(&format!("PRAGMA table_info({table})")).map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| Ok((row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?.unwrap_or_default())))
        .map_err(|error| error.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())
}

/// Workspaces created by older Unity builds can hold tables or columns the
/// current schema has dropped. They are created on the target, so copying a
/// workspace never loses data, and the current app simply ignores them.
fn ensure_on_target(source: &Connection, target: &Connection, table: &str, names: &[(String, String)]) -> Result<(), String> {
    let exists: bool = target
        .query_row(&format!("SELECT to_regclass('{}') IS NOT NULL", table.to_ascii_lowercase()), [], |row| row.get(0))
        .map_err(|error| error.to_string())?;
    if !exists {
        let definition: String = source
            .query_row("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?", [table], |row| row.get(0))
            .map_err(|error| error.to_string())?;
        // Its foreign keys may name tables that no longer exist, so they stay behind.
        let create = crate::sql::postgres_schema(&definition);
        target.execute_batch(create.lines().next().unwrap_or_default()).map_err(|error| format!("{table}: {error}"))?;
        return Ok(());
    }
    for (name, declared) in names {
        // SQLite lets a column have no type; TEXT can hold whatever it stored.
        let declared = if declared.trim().is_empty() { "TEXT" } else { declared };
        let column = crate::sql::postgres_column(&format!("{name} {declared}"));
        target
            .execute_batch(&format!("ALTER TABLE {table} ADD COLUMN IF NOT EXISTS {column}"))
            .map_err(|error| format!("{table}.{name}: {error}"))?;
    }
    Ok(())
}

fn count(connection: &Connection, table: &str) -> Result<u64, String> {
    connection
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get::<_, i64>(0))
        .map(|rows| rows as u64)
        .map_err(|error| error.to_string())
}

/// Copies every row of a SQLite workspace into an empty PostgreSQL workspace in
/// one transaction, then compares row counts table by table. The source is only
/// read, so a failed copy leaves both sides as they were.
///
/// Attachments stored as sidecar objects are embedded in the row, because a
/// PostgreSQL workspace has no folder beside it to hold them.
pub fn copy_sqlite_to_postgres(source_path: &Path, target: &AppDb) -> Result<CopyReport, String> {
    let source = Connection::open(source_path).map_err(|error| format!("cannot open {}: {error}", source_path.display()))?;
    let tables = source_tables(&source)?;
    target.with_conn(|connection| {
        let existing = count(connection, "board")? + count(connection, "card")?;
        if existing > 0 {
            return Err("That PostgreSQL database already has boards or cards. Copy into an empty database.".to_string());
        }
        let transaction = connection.transaction().map_err(|error| error.to_string())?;
        // Older workspaces hold rows whose parent was hard-deleted while SQLite's
        // foreign keys were off. Restored NOT VALID, the keys bind every new write
        // and leave those rows in place rather than losing them or failing the copy.
        let foreign_keys = {
            let mut statement = transaction
                .prepare("SELECT conrelid::regclass::text, conname::text, pg_get_constraintdef(oid) FROM pg_constraint WHERE contype = 'f' AND connamespace = current_schema()::regnamespace")
                .map_err(|error| error.to_string())?;
            let rows = statement
                .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))
                .map_err(|error| error.to_string())?;
            rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?
        };
        for (table, name, _) in &foreign_keys {
            transaction.execute_batch(&format!("ALTER TABLE {table} DROP CONSTRAINT {name}")).map_err(|error| error.to_string())?;
        }
        // new databases seed these two settings; the copied values replace them.
        transaction.execute("DELETE FROM workspace_setting", []).map_err(|error| error.to_string())?;
        let mut total = 0u64;
        for table in &tables {
            let declared = columns(&source, table)?;
            ensure_on_target(&source, &transaction, table, &declared)?;
            let names: Vec<String> = declared.into_iter().map(|(name, _)| name).collect();
            let select = format!("SELECT {} FROM {table}", names.join(", "));
            let placeholders = vec!["?"; names.len()].join(", ");
            let insert = format!("INSERT INTO {table} ({}) VALUES ({placeholders})", names.join(", "));
            let file_column = table.eq_ignore_ascii_case("attachment").then(|| names.iter().position(|n| n == "file")).flatten();
            let path_column = names.iter().position(|n| n == "filePath");
            let mut statement = source.prepare(&select).map_err(|error| error.to_string())?;
            let rows = statement
                .query_map([], |row| (0..names.len()).map(|index| row.get::<_, Value>(index)).collect::<Result<Vec<_>, _>>())
                .map_err(|error| error.to_string())?;
            for row in rows {
                let mut values = row.map_err(|error| error.to_string())?;
                if let (Some(file), Some(path)) = (file_column, path_column) {
                    if let (Value::Null, Value::Text(key)) = (&values[file], &values[path]) {
                        if crate::attachment_store::managed_hash(key).is_some() {
                            let bytes = crate::attachment_store::read(&source, None, key).map_err(|error| format!("attachment {key}: {error}"))?;
                            if let Some(bytes) = bytes {
                                values[file] = Value::Blob(bytes);
                                values[path] = Value::Null;
                            }
                        }
                    }
                }
                transaction.execute(&insert, values).map_err(|error| format!("{table}: {error}"))?;
                total += 1;
            }
            // Explicit ids do not advance the identity sequence; new rows must follow them.
            if names.iter().any(|name| name == "id") {
                transaction
                    .query_row(
                        &format!("SELECT setval(pg_get_serial_sequence('{0}', 'id'), COALESCE(MAX(id), 0) + 1, false) FROM {0}", table.to_ascii_lowercase()),
                        [],
                        |row| row.get::<_, i64>(0),
                    )
                    .map_err(|error| format!("{table}: {error}"))?;
            }
        }
        for (table, name, definition) in &foreign_keys {
            transaction
                .execute_batch(&format!("ALTER TABLE {table} ADD CONSTRAINT {name} {definition} NOT VALID"))
                .map_err(|error| format!("{table}: {error}"))?;
        }
        for table in &tables {
            let (from, to) = (count(&source, table)?, count(&transaction, table)?);
            if from != to {
                return Err(format!("{table}: copied {to} of {from} rows, so nothing was saved"));
            }
        }
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(CopyReport { tables: tables.len(), rows: total })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_password_never_stays_in_the_reference() {
        let (url, password) = split_password("postgres://kitty:s%40fe@db.example:5432/tasks?sslmode=require").unwrap();
        assert_eq!(url, "postgres://kitty@db.example:5432/tasks?sslmode=require");
        assert_eq!(password.as_deref(), Some("s@fe"));
        let (url, password) = split_password("postgresql://kitty@db.example/tasks?password=hunter2&sslmode=require").unwrap();
        assert_eq!(url, "postgresql://kitty@db.example/tasks?sslmode=require");
        assert_eq!(password.as_deref(), Some("hunter2"));
        let (url, password) = split_password("postgres://kitty@db.example/tasks").unwrap();
        assert_eq!((url.as_str(), password), ("postgres://kitty@db.example/tasks", None));
    }

    #[test]
    fn incomplete_or_foreign_urls_are_rejected() {
        assert!(split_password("http://kitty@db.example/tasks").is_err());
        assert!(split_password("postgres://kitty@db.example").is_err());
        assert!(split_password("postgres://db.example/tasks").is_err());
        assert!(split_password("not a url").is_err());
    }

    fn differences(at: &str, left: &serde_json::Value, right: &serde_json::Value) -> Vec<String> {
        use serde_json::Value as J;
        match (left, right) {
            (J::Object(a), J::Object(b)) => a.keys().chain(b.keys()).collect::<std::collections::BTreeSet<_>>().into_iter()
                .flat_map(|key| differences(&format!("{at}.{key}"), a.get(key).unwrap_or(&J::Null), b.get(key).unwrap_or(&J::Null))).collect(),
            (J::Array(a), J::Array(b)) if a.len() == b.len() => a.iter().zip(b).enumerate().flat_map(|(i, (x, y))| differences(&format!("{at}[{i}]"), x, y)).collect(),
            _ if left == right => Vec::new(),
            _ => vec![format!("{at}: {} != {}", left.to_string().chars().take(70).collect::<String>(), right.to_string().chars().take(70).collect::<String>())],
        }
    }

    /// Copies a real workspace and compares every board on both engines. Needs a
    /// disposable copy: `TASKITTY_TEST_COPY_SOURCE=<file> TASKITTY_TEST_POSTGRES=<url>
    /// cargo test -p taskitty --lib copied_workspace -- --ignored`.
    #[test]
    #[ignore]
    fn a_copied_workspace_reads_the_same_on_both_engines() {
        let (url, source) = (std::env::var("TASKITTY_TEST_POSTGRES").unwrap(), std::env::var("TASKITTY_TEST_COPY_SOURCE").unwrap());
        // TASKITTY_TEST_COPY_PUBLIC keeps the copy in the default schema for the Unity app.
        let target = if std::env::var("TASKITTY_TEST_COPY_PUBLIC").is_ok() {
            AppDb::open_postgres(&url, None).unwrap()
        } else {
            let schema = format!("copy_{}", std::process::id());
            let bootstrap = crate::sql::PostgresConnection::connect(&url, None).unwrap();
            Connection::Postgres(bootstrap).execute_batch(&format!("CREATE SCHEMA {schema}")).unwrap();
            let separator = if url.contains('?') { '&' } else { '?' };
            AppDb::open_postgres(&format!("{url}{separator}options=-csearch_path%3D{schema}"), None).unwrap()
        };
        let sqlite = AppDb::open(Path::new(&source)).unwrap();
        let report = copy_sqlite_to_postgres(Path::new(&source), &target).unwrap();
        println!("copied {report:?}");
        let boards = sqlite.with_conn(|c| crate::query::list_boards(c)).unwrap();
        assert_eq!(boards.len(), target.with_conn(|c| crate::query::list_boards(c)).unwrap().len());
        for board in boards {
            let on_sqlite = sqlite.with_conn(|c| crate::query::load_board(c, board.id)).unwrap();
            let on_postgres = target.with_conn(|c| crate::query::load_board(c, board.id)).unwrap();
            let mismatches = differences("", &serde_json::to_value(&on_sqlite).unwrap(), &serde_json::to_value(&on_postgres).unwrap());
            assert!(mismatches.is_empty(), "board {}: {} differences, first: {:#?}", board.name, mismatches.len(), &mismatches[..mismatches.len().min(6)]);
        }
        // New rows must continue after the copied ids.
        let list = target.with_conn(|c| c.query_row("SELECT MIN(id) FROM list", [], |r| r.get::<_, i64>(0))).unwrap();
        let highest = target.with_conn(|c| c.query_row("SELECT MAX(id) FROM card", [], |r| r.get::<_, i64>(0))).unwrap();
        let created = target.with_conn(|c| crate::mutate::add_task(c, list, "after the copy")).unwrap();
        assert!(created > highest, "{created} must follow {highest}");
    }

    /// Checks data written by the Unity app, and leaves the password in the vault
    /// for Unity to find: `TASKITTY_TEST_SHARED=<url without password>
    /// TASKITTY_TEST_SHARED_PASSWORD=<password> cargo test -p taskitty --lib shared_with_unity -- --ignored`.
    #[test]
    #[ignore]
    fn a_workspace_shared_with_unity_reads_here() {
        let url = std::env::var("TASKITTY_TEST_SHARED").unwrap();
        let password = std::env::var("TASKITTY_TEST_SHARED_PASSWORD").unwrap();
        save_password(&url, &password).unwrap();
        let shared = AppDb::open(Path::new(&url)).expect("opens with the vault password");
        let boards = shared.with_conn(|c| crate::query::list_boards(c)).unwrap();
        for board in &boards {
            let loaded = shared.with_conn(|c| crate::query::load_board(c, board.id)).unwrap();
            println!("{}: {} tasks", board.name, loaded.lists.iter().map(|l| l.tasks.len()).sum::<usize>());
        }
        let unity = boards.iter().find(|board| board.name == "Unity board").expect("Unity wrote a board");
        let loaded = shared.with_conn(|c| crate::query::load_board(c, unity.id)).unwrap();
        let task = loaded.lists.iter().flat_map(|l| &l.tasks).find(|t| t.name == "Renamed in Unity").expect("Unity wrote a task");
        assert!(task.done, "done flag crosses over");
        assert_eq!(task.tags.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Unity tag"]);
    }

    #[test]
    fn names_come_from_the_database() {
        assert_eq!(database_name("postgres://kitty@db.example:5432/tasks?sslmode=require"), "tasks");
    }
}
