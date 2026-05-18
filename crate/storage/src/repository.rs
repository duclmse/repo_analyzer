use std::path::Path;
use rusqlite::Connection;
use crate::{schema, StorageError};

pub struct Repository {
    /// SQLite connection. Accessible for power users (e.g. test helpers in other crates);
    /// prefer the typed query API for production use.
    pub conn: Connection,
}

pub fn open(path: &Path) -> Result<Repository, StorageError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(StorageError::Io)?;
    }
    let conn = Connection::open(path)?;
    // WAL mode + performance PRAGMAs (applied before schema so journal mode is set)
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous  = NORMAL;
         PRAGMA temp_store   = MEMORY;
         PRAGMA mmap_size    = 30000000000;
         PRAGMA cache_size   = -65536;
         PRAGMA foreign_keys = ON;",
    )?;
    schema::apply(&conn)?;
    Ok(Repository { conn })
}
