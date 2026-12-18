//! SQLite setup: sqlite-vec registration, pragmas, and schema migration.

use std::path::Path;
use std::sync::Once;

use rusqlite::Connection;

const INIT_SQL: &str = include_str!("../../migrations/0001_init.sql");

/// Register the statically linked sqlite-vec extension as an auto-extension so
/// every new connection in this process can use `vec0` and `vec_*` functions.
pub fn register_sqlite_vec() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: `sqlite3_vec_init` is the C entrypoint exported by the
        // bundled sqlite-vec crate and has the sqlite3_auto_extension ABI.
        #[allow(unsafe_code)]
        unsafe {
            rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute(
                sqlite_vec::sqlite3_vec_init as *const (),
            )));
        }
    });
}

/// Open (creating if needed) the Hippocompass database file and migrate it.
pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    register_sqlite_vec();
    let conn = Connection::open(path)?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

/// In-memory database for tests and smoke checks.
pub fn open_in_memory() -> rusqlite::Result<Connection> {
    register_sqlite_vec();
    let conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;",
    )
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(INIT_SQL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_enables_vec_and_fts() {
        let conn = open_in_memory().unwrap();

        let vec_version: String = conn
            .query_row("SELECT vec_version()", [], |row| row.get(0))
            .unwrap();
        assert!(!vec_version.is_empty(), "sqlite-vec should be loaded");

        conn.execute(
            "INSERT INTO thoughts (title, note_markdown, created_at, updated_at)
             VALUES ('Spaced repetition', 'Reviewing strengthens memory', 0, 0)",
            [],
        )
        .unwrap();

        let matches: i64 = conn
            .query_row(
                "SELECT count(*) FROM thoughts_fts WHERE thoughts_fts MATCH 'repetition'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(matches, 1, "FTS5 triggers should index new thoughts");

        // vec0 table accepts a 768-d vector for rowid 1.
        let vector = vec![0.0f32; 768];
        let bytes: &[u8] = unsafe {
            std::slice::from_raw_parts(
                vector.as_ptr().cast::<u8>(),
                std::mem::size_of_val(&vector[..]),
            )
        };
        conn.execute(
            "INSERT INTO vec_chunks (rowid, embedding) VALUES (1, ?1)",
            rusqlite::params![bytes],
        )
        .unwrap();
    }
}
