//! Prints the PostgreSQL workspace schema. The Unity app bundles this output as
//! `UR_TkPostgresSchema.cs`, so regenerate that file when the schema changes:
//! `cargo run -p taskitty --example print_postgres_schema`.

fn main() {
    print!("{}", taskitty_lib::sql::postgres_schema(taskitty_lib::db::SCHEMA));
}
