# PostgreSQL workspaces

A Taskitty workspace can live in a local SQLite file (the default, no setup
needed) or in a PostgreSQL database. Everything that works with a workspace, the
desktop app, the local API, the CLI and automation, uses the same code for both.

## Using one

Open **Workspaces → PostgreSQL workspace** in the desktop app and enter a URL such
as `postgres://user@host:5432/taskitty?sslmode=require`, plus the password.

- **Connect** uses the database as a workspace and creates its tables if it is empty.
- **Copy open workspace here** copies the open local workspace into an empty
  database, then switches to it. The local workspace is only read, so it stays
  available as your fallback.

Create the database first, for example:

```bash
docker run -d --name taskitty-postgres -e POSTGRES_PASSWORD=change-me -e POSTGRES_DB=taskitty -p 127.0.0.1:5432:5432 postgres:16
```

Use `sslmode=require` for anything that leaves your machine or private network.
Back up a PostgreSQL workspace with `pg_dump`; Taskitty's duplicate command is for
local files.

## How it works

- `src-tauri/src/sql.rs` provides the connection used by all query and mutation
  code. SQLite calls go straight to `rusqlite`. PostgreSQL statements pass through
  `to_postgres`, which rewrites parameters, `rowid`, `LIKE` and SQLite's `IS`.
- The PostgreSQL schema is generated from the SQLite one by `postgres_schema`, so
  they cannot drift. Booleans are `BIGINT` holding 0 or 1, because the app compares
  them as `deleted = 0` throughout. Identifiers are unquoted and fold to lower case.
- The `postgres` driver cannot run inside a Tokio runtime, so one worker thread owns
  each connection and the local API can call it from async handlers.
- Opening a workspace (`AppDb::open_postgres`) creates missing tables and runs the
  one-time milestone reconcile: milestones whose tasks were all done before
  milestones completed themselves are marked done. Several clients can open the
  same database at the same moment, so the reconcile writes its marker row
  (`workspace_setting`, key `milestone_auto_done_v1`) first, in one transaction
  with the update: one client runs it, the others wait and then skip it.
- The column migrations and repairs that `AppDb::open` runs on a local file are not
  run here. Every PostgreSQL workspace was created from a schema that already had
  those columns, and the server enforces the foreign keys for every client. The
  cross-board tag repair is left out because it takes several statements per card,
  which is not safe from clients that open the workspace at the same moment.

## Credentials

A workspace reference is the URL without its password, so it is safe in the
workspace registry and in `taskitty.json`. The password is stored in the OS
credential vault, keyed by that URL, and is removed when the workspace is removed
from Taskitty.

## Copying a workspace

`pg_workspace::copy_sqlite_to_postgres` runs in one transaction and compares row
counts for every table before committing, so a failed copy changes nothing.

- Attachments stored as files beside the workspace are embedded in the database,
  because a PostgreSQL workspace has no folder beside it.
- Tables and columns left over from older Unity builds are created on the target,
  so nothing is lost.
- Older workspaces can hold rows whose parent was hard-deleted while SQLite's
  foreign keys were off. Foreign keys are restored as `NOT VALID`: they apply to
  every new write and leave those old rows in place.

## Limits

These depend on a local file and stay on SQLite workspaces:

- Publishing a workspace as a shared online workspace.
- File-based attachment storage.
- The duplicate command.

The Android app and the shared server do not read PostgreSQL workspaces directly.

## Unity

The Unity app can open the same PostgreSQL workspace as the desktop app. Choose
**Tools > Taskitty > PostgreSQL Connection** and enter the same URL. On Windows it
reads the password the desktop app saved in the credential vault; elsewhere set
`TASKITTY_POSTGRES_PASSWORD`. The URL is kept in the database config asset without
the password.

- `UR_TkPostgres.cs` wraps Npgsql behind `IDbConnection`, translating SQL, parameters
  and column types, so Taskitty's data code is unchanged. Results are buffered,
  because that code runs queries while reading another query's rows.
- The Unity project bundles the schema as `UR_TkPostgresSchema.cs`. After changing the
  schema here, regenerate it with `cargo run -p taskitty --example print_postgres_schema`.
- `UR_TkPostgresSmokeTest` runs the real data classes in batch mode against a server,
  or against SQLite with `TASKITTY_TEST_SQLITE_DIR`.

Unity's backup and dump features work on local files, so back up with `pg_dump`.

## Testing

```bash
docker run -d --name taskitty-pg-test -e POSTGRES_PASSWORD=test-only -e POSTGRES_DB=taskitty -p 127.0.0.1:55432:5432 postgres:16
TASKITTY_TEST_POSTGRES='postgres://postgres:test-only@127.0.0.1:55432/taskitty?sslmode=disable' cargo test -p taskitty --lib
```

With `TASKITTY_TEST_POSTGRES` set, the database tests run on that server, each in
its own schema. To compare a real workspace on both engines, use a disposable copy
(with its `.taskitty-assets` folder beside it, if the workspace stores attachments
as files):

```bash
TASKITTY_TEST_COPY_SOURCE=/path/to/copy.sqlite TASKITTY_TEST_POSTGRES=... cargo test -p taskitty --lib copied_workspace -- --ignored --nocapture
```
