//! taskitty-sqlite2pg — dumps a Taskitty SQLite workspace as PostgreSQL SQL (task 127).
//!
//! Reads any `*.sqlite` file created by Taskitty (Rust or Unity) and emits a
//! Postgres-compatible script that loads every row into the schema defined in
//! `src-tauri/migrations/postgres_schema.sql`: one transaction, tables in
//! foreign-key-safe order, proper escaping of text/BLOB/boolean values, and a
//! `setval()` per table that re-syncs each identity sequence to `max(id)` so
//! future auto-assigned ids keep behaving like SQLite's rowid (max + 1).
//! Identifiers are emitted lowercased/unquoted: PostgreSQL folds unquoted
//! identifiers to lowercase, which is how the schema stores camelCase SQLite
//! columns and keeps the app's existing raw SQL working unchanged.
//!
//! Usage:
//! ```sh
//! cargo run -p taskitty-sqlite2pg -- <path-to-taskitty.sqlite> [--out dump.sql]
//! ```
//! The source database is opened strictly read-only; the file is never modified.

use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags};
use std::env;
use std::fs::File;
use std::io::{self, Write};
use std::process::ExitCode;

/// Foreign-key-safe table order (parents before children), matching the CREATE
/// order in `src-tauri/migrations/postgres_schema.sql`. Tables added by later
/// migrations that are not listed here get appended at the end with a warning.
const KNOWN_TABLES: &[&str] = &[
    "board", "member", "milestonecategory", "attachment", "note",
    "list", "milestone", "card", "tag", "checklist", "comment", "todo",
    "card_attachment", "card_milestone", "card_member", "board_member",
    "importedTask", "card_tag", "comment_attachment", "note_attachment",
    "mindmap_thought", "flow_chart",
];

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut db_path: Option<String> = None;
    let mut out_path: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("error: --out requires a file argument");
                    return ExitCode::FAILURE;
                }
                out_path = Some(args[i].clone());
            }
            other => {
                if db_path.is_some() {
                    eprintln!("error: unexpected extra argument '{other}'");
                    return ExitCode::FAILURE;
                }
                db_path = Some(other.to_string());
            }
        }
        i += 1;
    }
    let Some(db_path) = db_path else {
        eprintln!("usage: taskitty-sqlite2pg <path-to-taskitty.sqlite> [--out dump.sql]");
        return ExitCode::FAILURE;
    };

    match run(&db_path, out_path.as_deref()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(db_path: &str, out_path: Option<&str>) -> Result<(), String> {
    // Strictly read-only: the live workspace must never be modified or created.
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| format!("cannot open {db_path} read-only: {e}"))?;

    // Discover tables so additive migrations (new tables) are not silently lost.
    let present: Vec<String> = {
        let mut st = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };

    let mut tables: Vec<&str> = KNOWN_TABLES.iter().copied().collect();
    for name in &present {
        if !tables.contains(&name.as_str()) {
            eprintln!("warning: table '{name}' is not in the known FK-safe order; appending it last");
            tables.push(name.as_str());
        }
    }
    let missing: Vec<&str> = tables
        .iter()
        .copied()
        .filter(|t| !present.iter().any(|p| p == t))
        .collect();
    for name in &missing {
        eprintln!("note: table '{name}' does not exist in the source database; skipping");
    }

    let mut out: Box<dyn Write> = match out_path {
        Some(path) => Box::new(
            File::create(path).map_err(|e| format!("cannot create {path}: {e}"))?,
        ),
        None => Box::new(io::stdout()),
    };

    let generated = chrono_now();
    writeln!(out, "-- Taskitty SQLite -> PostgreSQL data dump (task 127)").unwrap();
    writeln!(out, "-- Source : {db_path}").unwrap();
    writeln!(out, "-- Time   : {generated}").unwrap();
    writeln!(out, "-- Apply src-tauri/migrations/postgres_schema.sql first, then this file.").unwrap();
    writeln!(out, "BEGIN;").unwrap();

    let mut total_rows: u64 = 0;
    for table in &tables {
        if !present.iter().any(|p| p == *table) {
            continue;
        }
        match dump_table(&conn, table, out.as_mut()) {
            Ok(count) => {
                total_rows += count;
                eprintln!("{table}: {count} row(s)");
            }
            Err(e) => return Err(format!("table '{table}': {e}")),
        }
    }

    writeln!(out, "COMMIT;").unwrap();
    out.flush().map_err(|e| e.to_string())?;
    eprintln!("total: {total_rows} row(s) across {} table(s)", tables.len());
    match out_path {
        Some(path) => eprintln!("wrote {path}"),
        None => eprintln!("(written to stdout)"),
    }
    Ok(())
}

#[derive(Debug)]
struct Column {
    name: String,
    declared_type: String,
    is_pk: bool,
}

/// Dumps one table as INSERT statements (plus a sequence re-sync) and returns
/// the number of rows written.
fn dump_table<W: Write + ?Sized>(conn: &Connection, table: &str, out: &mut W) -> Result<u64, String> {
    check_ident(table)?;
    let cols = columns(conn, table)?;

    // Deterministic row order: by id when the table has one.
    let mut select = format!("SELECT {} FROM {}", col_list(&cols), quote_ident(table));
    if cols.iter().any(|c| c.name == "id") {
        select.push_str(" ORDER BY id");
    }

    let rows: Vec<Vec<Value>> = {
        let mut st = conn.prepare(&select).map_err(|e| e.to_string())?;
        let mapped = st
            .query_map([], |row| (0..cols.len()).map(|i| row.get::<_, Value>(i)).collect())
            .map_err(|e| e.to_string())?;
        mapped.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };

    writeln!(out, "-- {table}: {} row(s)", rows.len()).unwrap();
    for row in &rows {
        let values: Vec<String> = row
            .iter()
            .zip(cols.iter())
            .map(|(v, c)| render(v, &c.declared_type))
            .collect();
        writeln!(
            out,
            "INSERT INTO {} ({}) VALUES ({});",
            quote_ident(table),
            cols.iter().map(|c| quote_ident(&c.name)).collect::<Vec<_>>().join(", "),
            values.join(", ")
        )
        .unwrap();
    }

    // Re-sync the identity sequence to max(id) so the next auto-assigned id is
    // max+1, exactly like SQLite's rowid behaviour. Only for known tables (all
    // of whose ids are identity columns in postgres_schema.sql).
    let has_id_pk = cols.iter().any(|c| c.name == "id" && c.is_pk);
    if rows.len() > 0 && has_id_pk && KNOWN_TABLES.contains(&table) {
        writeln!(
            out,
            "SELECT setval(pg_get_serial_sequence({}, 'id'), COALESCE((SELECT MAX(id) FROM {}), 1));",
            quote_str(&table.to_lowercase()),
            quote_ident(table)
        )
        .unwrap();
    }
    Ok(rows.len() as u64)
}

/// Column names + declared types via PRAGMA table_info (robust against the
/// additive migrations in db.rs, which change shapes over time).
fn columns(conn: &Connection, table: &str) -> Result<Vec<Column>, String> {
    let mut st = conn
        .prepare(&format!("PRAGMA table_info({})", quote_str(table)))
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map(
            [],
            |r| {
                Ok(Column {
                    name: r.get::<_, String>(1)?,
                    declared_type: r.get::<_, String>(2)?,
                    is_pk: r.get::<_, i64>(5)? > 0,
                })
            },
        )
        .map_err(|e| e.to_string())?;
    let mut cols = Vec::new();
    for row in rows {
        cols.push(row.map_err(|e| e.to_string())?);
    }
    if cols.is_empty() {
        return Err(format!("table '{table}' has no columns"));
    }
    Ok(cols)
}

fn col_list(cols: &[Column]) -> String {
    cols.iter().map(|c| quote_ident(&c.name)).collect::<Vec<_>>().join(", ")
}

/// Renders one SQLite value as a PostgreSQL literal. Boolean-typed columns are
/// stored as 0/1 integers in SQLite and emitted as true/false; BLOBs become
/// hex bytea; non-finite floats map to PG's NaN/Infinity literals.
fn render(value: &Value, declared_type: &str) -> String {
    let is_bool = declared_type.to_ascii_uppercase().contains("BOOL");
    match value {
        Value::Null => "NULL".to_string(),
        Value::Integer(i) => {
            if is_bool {
                if *i != 0 { "true".to_string() } else { "false".to_string() }
            } else {
                i.to_string()
            }
        }
        Value::Real(f) => match f {
            _ if f.is_nan() => "'NaN'".to_string(),
            _ if *f == f64::INFINITY => "'Infinity'".to_string(),
            _ if *f == f64::NEG_INFINITY => "'-Infinity'".to_string(),
            other => format!("{other}"),
        },
        Value::Text(s) => format!("'{}'", s.replace('\'', "''")),
        Value::Blob(b) => format!("'\\x{}'::bytea", hex_encode(b)),
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Taskitty identifiers are plain [A-Za-z0-9_]; refuse anything else so the
/// generated SQL never needs exotic quoting.
fn check_ident(name: &str) -> Result<(), String> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("identifier '{name}' is not a plain [A-Za-z0-9_] name"));
    }
    Ok(())
}

/// PostgreSQL folds unquoted identifiers to lowercase — which is exactly what
/// `postgres_schema.sql` relies on: camelCase SQLite columns become lowercase
/// PG columns, and the app's existing raw SQL (unquoted identifiers) resolves
/// identically. Emit names lowercased and unquoted so INSERTs resolve against
/// those folded columns; quote only if a name would be a reserved word.
fn quote_ident(name: &str) -> String {
    let lower = name.to_lowercase();
    const RESERVED: &[&str] = &[
        "all", "analyse", "analyze", "and", "any", "array", "as", "asc",
        "asymmetric", "authorization", "binary", "both", "case", "cast",
        "check", "collate", "column", "concurrently", "constraint",
        "create", "cross", "current_catalog", "current_date",
        "current_role", "current_schema", "current_time",
        "current_timestamp", "current_user", "default", "deferrable",
        "desc", "distinct", "do", "else", "end", "except", "fetch", "for",
        "foreign", "freeze", "from", "full", "grant", "group", "having",
        "ilike", "in", "initially", "inner", "intersect", "into", "is",
        "isnull", "join", "lateral", "leading", "left", "like", "limit",
        "localtime", "localtimestamp", "natural", "not", "notnull", "null",
        "offset", "on", "only", "or", "order", "outer", "overlaps",
        "placing", "primary", "references", "returning", "right",
        "select", "session_user", "similar", "some", "symmetric", "table",
        "tablesample", "then", "to", "trailing", "treat", "union", "unique",
        "user", "using", "variadic", "verbose", "when", "where", "window",
        "with",
    ];
    if RESERVED.contains(&lower.as_str()) {
        format!("\"{lower}\"")
    } else {
        lower
    }
}

fn quote_str(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// UTC timestamp in Taskitty's ISO-8601 convention (see db.rs::now_utc).
fn chrono_now() -> String {
    use chrono::{SecondsFormat, Utc};
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

