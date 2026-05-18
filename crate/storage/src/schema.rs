use rusqlite::Connection;
use crate::StorageError;

pub const VERSION: u32 = 1;

const DDL: &str = "
CREATE TABLE IF NOT EXISTS files (
    id       INTEGER PRIMARY KEY,
    path     TEXT    NOT NULL UNIQUE,
    hash     BLOB    NOT NULL,
    size     INTEGER NOT NULL,
    modified INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS packages (
    id   INTEGER PRIMARY KEY,
    name TEXT    NOT NULL UNIQUE
);

CREATE TABLE IF NOT EXISTS classes (
    id           INTEGER PRIMARY KEY,
    file_id      INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    package_id   INTEGER REFERENCES packages(id),
    class_name   TEXT    NOT NULL,
    kind         TEXT    NOT NULL,
    superclass   TEXT,
    start_line   INTEGER NOT NULL,
    end_line     INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_classes_file ON classes(file_id);
CREATE INDEX IF NOT EXISTS idx_classes_name ON classes(class_name);

CREATE TABLE IF NOT EXISTS methods (
    id                   INTEGER PRIMARY KEY,
    class_id             INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
    method_name          TEXT    NOT NULL,
    return_type          TEXT    NOT NULL,
    start_line           INTEGER NOT NULL,
    end_line             INTEGER NOT NULL,
    line_count           INTEGER NOT NULL,
    complexity           INTEGER NOT NULL,
    cognitive_complexity INTEGER NOT NULL,
    max_nesting          INTEGER NOT NULL,
    param_count          INTEGER NOT NULL,
    visibility           TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_methods_class      ON methods(class_id);
CREATE INDEX IF NOT EXISTS idx_methods_name       ON methods(method_name);
CREATE INDEX IF NOT EXISTS idx_methods_complexity ON methods(complexity);

CREATE TABLE IF NOT EXISTS symbol_refs (
    id            INTEGER PRIMARY KEY,
    source_method INTEGER NOT NULL REFERENCES methods(id) ON DELETE CASCADE,
    target_symbol TEXT    NOT NULL,
    ref_kind      TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_refs_target ON symbol_refs(target_symbol);

CREATE TABLE IF NOT EXISTS diagnostics (
    id          INTEGER PRIMARY KEY,
    file_id     INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    rule_id     TEXT    NOT NULL,
    severity    TEXT    NOT NULL,
    start_line  INTEGER NOT NULL,
    end_line    INTEGER NOT NULL,
    start_byte  INTEGER NOT NULL,
    end_byte    INTEGER NOT NULL,
    message     TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_diagnostics_file ON diagnostics(file_id);
CREATE INDEX IF NOT EXISTS idx_diagnostics_rule ON diagnostics(rule_id);

CREATE TABLE IF NOT EXISTS file_deps (
    file_id    INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    depends_on INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    dep_kind   TEXT    NOT NULL,
    PRIMARY KEY (file_id, depends_on, dep_kind)
);
";

pub fn apply(conn: &Connection) -> Result<(), StorageError> {
    let version: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    match version.cmp(&VERSION) {
        std::cmp::Ordering::Equal => Ok(()),
        std::cmp::Ordering::Less if version == 0 => {
            conn.execute_batch(DDL)?;
            conn.pragma_update(None, "user_version", VERSION)?;
            Ok(())
        }
        // version > 0 and < VERSION: migration chain goes here in future versions
        _ => Ok(()),
    }
}
