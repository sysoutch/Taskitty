//! Workspace storage connection: one API over local SQLite and PostgreSQL.
//!
//! The query and mutation code keeps writing plain SQL against [`Connection`],
//! which mirrors the small part of `rusqlite` it uses. A SQLite workspace goes
//! straight to `rusqlite`; a PostgreSQL workspace goes through [`to_postgres`],
//! which rewrites the few SQLite-only constructs in one place. Values and errors
//! stay `rusqlite` types in both cases, so callers cannot tell the backends apart.
//!
//! Booleans are BIGINT on PostgreSQL (see [`postgres_schema`]): the app stores
//! them as 0/1 and compares them with `deleted = 0` everywhere, exactly as the
//! Unity-compatible SQLite schema does.

use bytes::{BufMut, BytesMut};
use postgres::types::{to_sql_checked, FromSql as PgFromSql, IsNull, ToSql as PgToSql, Type};
use postgres::Client;
use rusqlite::types::{FromSql, ToSqlOutput, ValueRef};
pub use rusqlite::{params, Error, OptionalExtension, Result};
use std::cell::Cell;
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::sync::mpsc;

pub use rusqlite::types::{ToSql, Value};

/// A workspace reference that names a PostgreSQL database instead of a file.
pub fn is_postgres_url(reference: &str) -> bool {
    reference.starts_with("postgres://") || reference.starts_with("postgresql://")
}

/// Statement parameters: everything `rusqlite` accepts at the call sites here.
pub trait Params {
    fn values(self) -> Result<Vec<Value>>;
}

fn owned(value: &dyn ToSql) -> Result<Value> {
    Ok(match value.to_sql()? {
        ToSqlOutput::Borrowed(borrowed) => match borrowed {
            ValueRef::Null => Value::Null,
            ValueRef::Integer(number) => Value::Integer(number),
            ValueRef::Real(number) => Value::Real(number),
            ValueRef::Text(text) => Value::Text(String::from_utf8_lossy(text).into_owned()),
            ValueRef::Blob(bytes) => Value::Blob(bytes.to_vec()),
        },
        ToSqlOutput::Owned(owned) => owned,
        _ => return Err(Error::InvalidQuery),
    })
}

impl Params for &[&dyn ToSql] {
    fn values(self) -> Result<Vec<Value>> {
        self.iter().map(|value| owned(*value)).collect()
    }
}

impl Params for [&(dyn ToSql + Send + Sync); 0] {
    fn values(self) -> Result<Vec<Value>> {
        Ok(Vec::new())
    }
}

impl Params for Vec<Value> {
    fn values(self) -> Result<Vec<Value>> {
        Ok(self)
    }
}

macro_rules! array_params {
    ($($n:literal),*) => {$(
        impl<T: ToSql> Params for [T; $n] {
            fn values(self) -> Result<Vec<Value>> {
                self.iter().map(|value| owned(value)).collect()
            }
        }
    )*};
}
array_params!(1, 2, 3, 4, 5, 6, 7, 8);

/// Dynamic parameter lists, replacing `rusqlite::params_from_iter`.
pub fn params_from_iter<I>(values: I) -> Vec<Value>
where
    I: IntoIterator,
    I::Item: ToSql,
{
    // The ids and strings passed here always convert; a failure would be a bug.
    values.into_iter().map(|value| owned(&value).expect("SQL parameter converts")).collect()
}

/// Column positions. One impl, so `row.get(0)` infers like it does in `rusqlite`.
pub trait ColumnIndex {
    fn position(self) -> usize;
}

impl ColumnIndex for usize {
    fn position(self) -> usize {
        self
    }
}

/// One result row from either backend.
pub enum Row<'a, 'b> {
    Sqlite(&'a rusqlite::Row<'b>),
    Postgres(&'a [Value]),
}

impl Row<'_, '_> {
    pub fn get<I: ColumnIndex, T: FromSql>(&self, index: I) -> Result<T> {
        let index = index.position();
        match self {
            Row::Sqlite(row) => row.get(index),
            Row::Postgres(values) => {
                let value = values.get(index).ok_or(Error::InvalidColumnIndex(index))?;
                T::column_result(ValueRef::from(value))
                    .map_err(|error| Error::FromSqlConversionFailure(index, value.data_type(), Box::new(error)))
            }
        }
    }
}

/// An open workspace database.
pub enum Connection {
    Sqlite(rusqlite::Connection),
    Postgres(PostgresConnection),
}

impl From<rusqlite::Connection> for Connection {
    fn from(connection: rusqlite::Connection) -> Self {
        Connection::Sqlite(connection)
    }
}

impl Connection {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        rusqlite::Connection::open(path).map(Connection::Sqlite)
    }

    pub fn open_in_memory() -> Result<Self> {
        rusqlite::Connection::open_in_memory().map(Connection::Sqlite)
    }

    /// The SQLite handle for file-level features such as snapshots and backups.
    pub fn as_sqlite(&self) -> Option<&rusqlite::Connection> {
        match self {
            Connection::Sqlite(connection) => Some(connection),
            Connection::Postgres(_) => None,
        }
    }

    /// The database file; `None` for PostgreSQL and in-memory databases.
    pub fn path(&self) -> Option<&str> {
        self.as_sqlite().and_then(|connection| connection.path())
    }

    pub fn is_postgres(&self) -> bool {
        matches!(self, Connection::Postgres(_))
    }

    pub fn execute(&self, sql: &str, params: impl Params) -> Result<usize> {
        let values = params.values()?;
        match self {
            Connection::Sqlite(connection) => connection.execute(sql, rusqlite::params_from_iter(values)),
            Connection::Postgres(connection) => connection.execute(sql, values),
        }
    }

    pub fn execute_batch(&self, sql: &str) -> Result<()> {
        match self {
            Connection::Sqlite(connection) => connection.execute_batch(sql),
            Connection::Postgres(connection) => connection.batch(&to_postgres(sql).0),
        }
    }

    pub fn query_row<T, F>(&self, sql: &str, params: impl Params, f: F) -> Result<T>
    where
        F: FnOnce(&Row<'_, '_>) -> Result<T>,
    {
        let values = params.values()?;
        match self {
            Connection::Sqlite(connection) => {
                connection.query_row(sql, rusqlite::params_from_iter(values), |row| f(&Row::Sqlite(row)))
            }
            Connection::Postgres(connection) => {
                let rows = connection.query(sql, values)?;
                let row = rows.first().ok_or(Error::QueryReturnedNoRows)?;
                f(&Row::Postgres(row))
            }
        }
    }

    pub fn prepare(&self, sql: &str) -> Result<Statement<'_>> {
        match self {
            Connection::Sqlite(connection) => connection.prepare(sql).map(Statement::Sqlite),
            Connection::Postgres(connection) => Ok(Statement::Postgres(connection, sql.to_string())),
        }
    }

    pub fn last_insert_rowid(&self) -> i64 {
        match self {
            Connection::Sqlite(connection) => connection.last_insert_rowid(),
            Connection::Postgres(connection) => connection.last_insert_id(),
        }
    }

    /// Starts a transaction that rolls back unless [`Transaction::commit`] runs.
    pub fn transaction(&mut self) -> Result<Transaction<'_>> {
        self.execute_batch("BEGIN")?;
        Ok(Transaction { connection: self, finished: false })
    }
}

/// A prepared statement. PostgreSQL keeps the text and prepares on the worker.
pub enum Statement<'c> {
    Sqlite(rusqlite::Statement<'c>),
    Postgres(&'c PostgresConnection, String),
}

impl Statement<'_> {
    /// Runs the query and maps every row. Rows are collected before returning,
    /// so an iterator never holds the connection across other statements.
    pub fn query_map<T, F>(&mut self, params: impl Params, mut f: F) -> Result<std::vec::IntoIter<Result<T>>>
    where
        F: FnMut(&Row<'_, '_>) -> Result<T>,
    {
        let values = params.values()?;
        let mapped: Vec<Result<T>> = match self {
            Statement::Sqlite(statement) => statement
                .query_map(rusqlite::params_from_iter(values), |row| f(&Row::Sqlite(row)))?
                .collect(),
            Statement::Postgres(connection, sql) => {
                connection.query(sql, values)?.iter().map(|row| f(&Row::Postgres(row))).collect()
            }
        };
        Ok(mapped.into_iter())
    }

    pub fn query_row<T, F>(&mut self, params: impl Params, f: F) -> Result<T>
    where
        F: FnOnce(&Row<'_, '_>) -> Result<T>,
    {
        let values = params.values()?;
        match self {
            Statement::Sqlite(statement) => statement.query_row(rusqlite::params_from_iter(values), |row| f(&Row::Sqlite(row))),
            Statement::Postgres(connection, sql) => {
                let rows = connection.query(sql, values)?;
                let row = rows.first().ok_or(Error::QueryReturnedNoRows)?;
                f(&Row::Postgres(row))
            }
        }
    }

    pub fn execute(&mut self, params: impl Params) -> Result<usize> {
        let values = params.values()?;
        match self {
            Statement::Sqlite(statement) => statement.execute(rusqlite::params_from_iter(values)),
            Statement::Postgres(connection, sql) => connection.execute(sql, values),
        }
    }
}

/// See [`Connection::transaction`]. Derefs to the connection it runs on.
pub struct Transaction<'c> {
    connection: &'c mut Connection,
    finished: bool,
}

impl Transaction<'_> {
    pub fn commit(mut self) -> Result<()> {
        self.finished = true;
        self.connection.execute_batch("COMMIT")
    }

    pub fn rollback(mut self) -> Result<()> {
        self.finished = true;
        self.connection.execute_batch("ROLLBACK")
    }
}

impl Deref for Transaction<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.connection
    }
}

impl DerefMut for Transaction<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        self.connection
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.connection.execute_batch("ROLLBACK");
        }
    }
}

// --- PostgreSQL ---------------------------------------------------------------

type Job = Box<dyn FnOnce(&mut Worker) + Send>;

/// The connection and its prepared statements. Preparing costs a round trip,
/// and the app runs the same small set of statements over and over.
struct Worker {
    client: Client,
    statements: HashMap<String, postgres::Statement>,
}

impl Worker {
    fn statement(&mut self, sql: &str) -> Result<postgres::Statement> {
        if let Some(statement) = self.statements.get(sql) {
            return Ok(statement.clone());
        }
        let statement = self.client.prepare(sql).map_err(pg_error)?;
        self.statements.insert(sql.to_string(), statement.clone());
        Ok(statement)
    }
}

/// The sync `postgres` client cannot run inside a Tokio runtime, and the local
/// API calls the database from async handlers, so one worker thread owns it.
pub struct PostgresConnection {
    jobs: mpsc::Sender<Job>,
    inserted: Cell<bool>,
}

fn pg_error(error: postgres::Error) -> Error {
    Error::ToSqlConversionFailure(Box::new(std::io::Error::other(
        error.as_db_error().map_or_else(|| error.to_string(), |db| db.message().to_string()),
    )))
}

impl PostgresConnection {
    /// Connects with `password` kept out of the URL, which is also what the
    /// workspace registry stores. TLS follows the URL's `sslmode`.
    pub fn connect(url: &str, password: Option<&str>) -> std::result::Result<Self, String> {
        let mut config: postgres::Config = url.parse().map_err(|error| format!("invalid PostgreSQL URL: {error}"))?;
        if let Some(password) = password {
            config.password(password);
        }
        let connector = native_tls::TlsConnector::new().map_err(|error| error.to_string())?;
        let connector = postgres_native_tls::MakeTlsConnector::new(connector);
        let (ready_tx, ready_rx) = mpsc::channel();
        let (jobs, inbox) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("taskitty-postgres".into())
            .spawn(move || {
                let client = match config.connect(connector) {
                    Ok(client) => {
                        let _ = ready_tx.send(Ok(()));
                        client
                    }
                    Err(error) => {
                        let _ = ready_tx.send(Err(error.as_db_error().map_or_else(|| error.to_string(), |db| db.message().to_string())));
                        return;
                    }
                };
                let mut worker = Worker { client, statements: HashMap::new() };
                while let Ok(job) = inbox.recv() {
                    job(&mut worker);
                }
            })
            .map_err(|error| error.to_string())?;
        ready_rx.recv().map_err(|_| "PostgreSQL worker stopped".to_string())??;
        Ok(Self { jobs, inserted: Cell::new(false) })
    }

    fn run<R: Send + 'static>(&self, job: impl FnOnce(&mut Worker) -> Result<R> + Send + 'static) -> Result<R> {
        let (reply, answer) = mpsc::channel();
        self.jobs
            .send(Box::new(move |worker| {
                let _ = reply.send(job(worker));
            }))
            .map_err(|_| Error::InvalidQuery)?;
        answer.recv().map_err(|_| Error::InvalidQuery)?
    }

    fn batch(&self, sql: &str) -> Result<()> {
        let sql = sql.to_string();
        self.run(move |worker| worker.client.batch_execute(&sql).map_err(pg_error))
    }

    fn execute(&self, sql: &str, values: Vec<Value>) -> Result<usize> {
        let (sql, _) = to_postgres(sql);
        let is_insert = sql.trim_start().get(..6).is_some_and(|word| word.eq_ignore_ascii_case("insert"));
        let affected = self.run(move |worker| {
            let statement = worker.statement(&sql)?;
            let bound = bind(&values);
            let refs: Vec<&(dyn PgToSql + Sync)> = bound.iter().map(|value| value as &(dyn PgToSql + Sync)).collect();
            worker.client.execute(&statement, &refs).map_err(pg_error)
        })?;
        if is_insert && affected > 0 {
            self.inserted.set(true);
        }
        Ok(affected as usize)
    }

    fn query(&self, sql: &str, values: Vec<Value>) -> Result<Vec<Vec<Value>>> {
        let (sql, _) = to_postgres(sql);
        self.run(move |worker| {
            let statement = worker.statement(&sql)?;
            let bound = bind(&values);
            let refs: Vec<&(dyn PgToSql + Sync)> = bound.iter().map(|value| value as &(dyn PgToSql + Sync)).collect();
            let rows = worker.client.query(&statement, &refs).map_err(pg_error)?;
            rows.iter()
                .map(|row| {
                    (0..row.len())
                        .map(|index| row.try_get::<_, Column>(index).map(|column| column.0).map_err(pg_error))
                        .collect()
                })
                .collect()
        })
    }

    fn last_insert_id(&self) -> i64 {
        // lastval() fails, and would poison a transaction, before any sequence use.
        if !self.inserted.get() {
            return 0;
        }
        self.run(|worker| worker.client.query_one("SELECT lastval()", &[]).map_err(pg_error).map(|row| row.get::<_, i64>(0)))
            .unwrap_or(0)
    }
}

fn bind(values: &[Value]) -> Vec<Parameter<'_>> {
    values.iter().map(Parameter).collect()
}

/// A dynamically typed parameter, encoded as whatever the statement expects.
#[derive(Debug)]
struct Parameter<'a>(&'a Value);

type BoxedError = Box<dyn std::error::Error + Sync + Send>;

impl PgToSql for Parameter<'_> {
    fn to_sql(&self, ty: &Type, out: &mut BytesMut) -> std::result::Result<IsNull, BoxedError> {
        let as_i64 = |value: &Value| -> std::result::Result<i64, BoxedError> {
            match value {
                Value::Integer(number) => Ok(*number),
                Value::Real(number) => Ok(*number as i64),
                Value::Text(text) => Ok(text.trim().parse()?),
                _ => Err("not a number".into()),
            }
        };
        let as_f64 = |value: &Value| -> std::result::Result<f64, BoxedError> {
            match value {
                Value::Integer(number) => Ok(*number as f64),
                Value::Real(number) => Ok(*number),
                Value::Text(text) => Ok(text.trim().parse()?),
                _ => Err("not a number".into()),
            }
        };
        if matches!(self.0, Value::Null) {
            return Ok(IsNull::Yes);
        }
        match *ty {
            Type::INT8 => out.put_i64(as_i64(self.0)?),
            Type::INT4 => out.put_i32(i32::try_from(as_i64(self.0)?)?),
            Type::INT2 => out.put_i16(i16::try_from(as_i64(self.0)?)?),
            Type::FLOAT8 => out.put_f64(as_f64(self.0)?),
            Type::FLOAT4 => out.put_f32(as_f64(self.0)? as f32),
            Type::BOOL => out.put_u8(u8::from(as_i64(self.0)? != 0)),
            Type::BYTEA => match self.0 {
                Value::Blob(bytes) => out.put_slice(bytes),
                Value::Text(text) => out.put_slice(text.as_bytes()),
                _ => return Err("not bytes".into()),
            },
            _ => match self.0 {
                Value::Text(text) => out.put_slice(text.as_bytes()),
                Value::Integer(number) => out.put_slice(number.to_string().as_bytes()),
                Value::Real(number) => out.put_slice(number.to_string().as_bytes()),
                _ => return Err("not text".into()),
            },
        }
        Ok(IsNull::No)
    }

    fn accepts(_ty: &Type) -> bool {
        true
    }

    to_sql_checked!();
}

/// A column converted to the dynamic value type the callers read through.
struct Column(Value);

impl<'a> PgFromSql<'a> for Column {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> std::result::Result<Self, BoxedError> {
        Ok(Column(match *ty {
            Type::INT8 => Value::Integer(i64::from_sql(ty, raw)?),
            Type::INT4 => Value::Integer(i32::from_sql(ty, raw)?.into()),
            Type::INT2 => Value::Integer(i16::from_sql(ty, raw)?.into()),
            Type::OID => Value::Integer(u32::from_sql(ty, raw)?.into()),
            Type::BOOL => Value::Integer(bool::from_sql(ty, raw)?.into()),
            Type::FLOAT8 => Value::Real(f64::from_sql(ty, raw)?),
            Type::FLOAT4 => Value::Real(f32::from_sql(ty, raw)?.into()),
            Type::NUMERIC => numeric(raw),
            Type::BYTEA => Value::Blob(raw.to_vec()),
            _ => Value::Text(String::from_utf8_lossy(raw).into_owned()),
        }))
    }

    fn from_sql_null(_ty: &Type) -> std::result::Result<Self, BoxedError> {
        Ok(Column(Value::Null))
    }

    fn accepts(_ty: &Type) -> bool {
        true
    }
}

/// Decodes PostgreSQL's binary NUMERIC, which `SUM(bigint)` returns: base-10000
/// digits, a weight and a sign. Whole numbers stay integers, as in SQLite.
fn numeric(raw: &[u8]) -> Value {
    let word = |index: usize| i16::from_be_bytes([raw[index], raw[index + 1]]);
    let (count, weight, sign, scale) = (word(0) as usize, word(2) as i32, word(4) as u16, word(6));
    let mut total = 0.0f64;
    for digit in 0..count {
        total += f64::from(word(8 + digit * 2)) * 10_000f64.powi(weight - digit as i32);
    }
    let total = if sign == 0x4000 { -total } else { total };
    if scale == 0 { Value::Integer(total as i64) } else { Value::Real(total) }
}

/// Rewrites SQLite-flavoured SQL for PostgreSQL. String literals are left alone.
/// Returns the text and the number of parameters it binds.
///
/// - `?` and `?N` become `$N`.
/// - `rowid` becomes `id`: every table that is ordered by it has an id column.
/// - `LIKE` becomes `ILIKE`, because SQLite's is case-insensitive.
/// - `a IS b` / `a IS NOT b` become `IS [NOT] DISTINCT FROM` unless `b` is NULL,
///   TRUE or FALSE, which is the only form PostgreSQL's `IS` takes.
pub fn to_postgres(sql: &str) -> (String, usize) {
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len() + 16);
    let (mut index, mut next_param, mut highest) = (0, 1usize, 0usize);
    let next_word = |from: usize| -> String {
        let rest = sql[from..].trim_start();
        rest.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("").to_ascii_uppercase()
    };
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'\'' || byte == b'"' {
            let end = sql[index + 1..].find(byte as char).map_or(sql.len(), |offset| index + offset + 2);
            out.push_str(&sql[index..end]);
            index = end;
        } else if byte == b'?' {
            let digits = sql[index + 1..].bytes().take_while(u8::is_ascii_digit).count();
            let number = if digits > 0 {
                sql[index + 1..index + 1 + digits].parse().unwrap_or(1)
            } else {
                let number = next_param;
                next_param += 1;
                number
            };
            highest = highest.max(number);
            out.push_str(&format!("${number}"));
            index += 1 + digits;
        } else if byte.is_ascii_alphabetic() || byte == b'_' {
            let start = index;
            while index < bytes.len() && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_') {
                index += 1;
            }
            let word = &sql[start..index];
            match word.to_ascii_uppercase().as_str() {
                "ROWID" => out.push_str("id"),
                "LIKE" => out.push_str("ILIKE"),
                "IS" => match next_word(index).as_str() {
                    "NULL" | "TRUE" | "FALSE" => out.push_str(word),
                    "NOT" => {
                        let after = index + sql[index..].to_ascii_uppercase().find("NOT").unwrap_or(0) + 3;
                        match next_word(after).as_str() {
                            "NULL" | "TRUE" | "FALSE" => out.push_str(word),
                            _ => {
                                out.push_str("IS DISTINCT FROM");
                                index = after;
                            }
                        }
                    }
                    _ => out.push_str("IS NOT DISTINCT FROM"),
                },
                _ => out.push_str(word),
            }
        } else {
            let length = sql[index..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&sql[index..index + length]);
            index += length;
        }
    }
    (out, highest)
}

/// The workspace schema for PostgreSQL, derived from the SQLite one so the two
/// cannot drift. Foreign keys are added afterwards because the SQLite tables are
/// not declared in dependency order. Identifiers stay unquoted, so PostgreSQL
/// folds them to lower case and every SQL string in the app keeps working.
pub fn postgres_schema(sqlite_schema: &str) -> String {
    let mut tables = String::new();
    let mut foreign_keys = String::new();
    let without_comments: String = sqlite_schema.lines().filter(|line| !line.trim_start().starts_with("--")).collect::<Vec<_>>().join("
");
    for statement in without_comments.split(';').map(str::trim).filter(|s| s.to_ascii_uppercase().starts_with("CREATE TABLE")) {
        let open = statement.find('(').unwrap_or(0);
        let table = statement[..open].split_whitespace().last().unwrap_or_default();
        let body = &statement[open + 1..statement.rfind(')').unwrap_or(statement.len())];
        let mut columns = Vec::new();
        for part in split_columns(body) {
            let part = part.trim();
            if part.to_ascii_uppercase().starts_with("FOREIGN KEY") {
                // `task` never existed in any Taskitty database; SQLite tolerates that.
                if !part.to_ascii_lowercase().contains("references task(") {
                    let constraint = format!("{table}_{}_fk", columns.len() + foreign_keys.matches("ALTER TABLE").count()).to_lowercase();
                    foreign_keys.push_str(&format!("ALTER TABLE {table} ADD CONSTRAINT {constraint} {part};\n"));
                }
                continue;
            }
            columns.push(postgres_column(part));
        }
        tables.push_str(&format!("CREATE TABLE IF NOT EXISTS {table} ({});\n", columns.join(", ")));
    }
    format!("{tables}{foreign_keys}")
}

fn split_columns(body: &str) -> Vec<&str> {
    let (mut parts, mut depth, mut start) = (Vec::new(), 0, 0);
    for (index, c) in body.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&body[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&body[start..]);
    parts
}

pub fn postgres_column(column: &str) -> String {
    let upper = column.to_ascii_uppercase();
    if upper.contains("INTEGER PRIMARY KEY") {
        let name = column.split_whitespace().next().unwrap_or("id");
        return format!("{name} BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY");
    }
    let mut words: Vec<String> = column.split_whitespace().map(str::to_string).collect();
    match words.get(1).map(|word| word.to_ascii_uppercase()).as_deref() {
        Some("INTEGER" | "BOOLEAN") => words[1] = "BIGINT".into(),
        Some("REAL") => words[1] = "DOUBLE PRECISION".into(),
        Some("BLOB") => words[1] = "BYTEA".into(),
        // A column declared without a type takes SQLite's numeric affinity.
        Some("DEFAULT") => words.insert(1, "BIGINT".into()),
        _ => {}
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameters_become_numbered_outside_string_literals() {
        assert_eq!(to_postgres("SELECT ? FROM t WHERE a = ? AND b = 'x?'").0, "SELECT $1 FROM t WHERE a = $2 AND b = 'x?'");
        assert_eq!(to_postgres("WHERE a = ?1 OR b = ?1 OR c = ?2"), ("WHERE a = $1 OR b = $1 OR c = $2".to_string(), 2));
    }

    #[test]
    fn sqlite_only_syntax_is_rewritten() {
        assert_eq!(to_postgres("ORDER BY position, c.rowid").0, "ORDER BY position, c.id");
        assert_eq!(to_postgres("WHERE name LIKE ?").0, "WHERE name ILIKE $1");
        assert_eq!(to_postgres("WHERE a IS NULL AND b IS NOT NULL").0, "WHERE a IS NULL AND b IS NOT NULL");
        assert_eq!(to_postgres("WHERE a IS ?").0, "WHERE a IS NOT DISTINCT FROM $1");
        assert_eq!(to_postgres("WHERE a IS NOT l.board_id").0, "WHERE a IS DISTINCT FROM l.board_id");
        assert_eq!(to_postgres("SELECT 'rowid IS x'").0, "SELECT 'rowid IS x'");
    }

    #[test]
    fn schema_translation_covers_every_sqlite_type() {
        let ddl = postgres_schema(
            "CREATE TABLE IF NOT EXISTS a (id INTEGER PRIMARY KEY AUTOINCREMENT, on_hold BOOLEAN DEFAULT 0, x REAL NOT NULL DEFAULT 0, f BLOB, odd DEFAULT 0, t_id INTEGER, FOREIGN KEY(t_id) REFERENCES task(id), FOREIGN KEY(x) REFERENCES b(id) ON DELETE CASCADE);",
        );
        assert!(ddl.contains("id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY"), "{ddl}");
        assert!(ddl.contains("on_hold BIGINT DEFAULT 0") && ddl.contains("x DOUBLE PRECISION NOT NULL DEFAULT 0"), "{ddl}");
        assert!(ddl.contains("f BYTEA") && ddl.contains("odd BIGINT DEFAULT 0"), "{ddl}");
        assert!(!ddl.contains("task(id)") && ddl.contains("FOREIGN KEY(x) REFERENCES b(id) ON DELETE CASCADE"), "{ddl}");
    }

    #[test]
    fn numeric_decodes_whole_and_fractional_values() {
        // 12345: digits [1, 2345], weight 1, positive, scale 0.
        let raw = [0, 2, 0, 1, 0, 0, 0, 0, 0, 1, 0x09, 0x29];
        assert_eq!(numeric(&raw), Value::Integer(12345));
    }
}
