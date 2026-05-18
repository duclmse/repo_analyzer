use rusqlite::Connection;
use crate::StorageError;

pub const VERSION: u32 = 3;

/// Full DDL for a fresh database (version 3).
const DDL_V3: &str = "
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

CREATE TABLE IF NOT EXISTS imports (
    id          INTEGER PRIMARY KEY,
    file_id     INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    import_name TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_imports_name ON imports(import_name);
CREATE INDEX IF NOT EXISTS idx_imports_file ON imports(file_id);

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

CREATE TABLE IF NOT EXISTS class_refs (
    id          INTEGER PRIMARY KEY,
    from_class  INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
    target_name TEXT    NOT NULL,
    ref_kind    TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_class_refs_target ON class_refs(target_name);

CREATE TABLE IF NOT EXISTS method_calls (
    id             INTEGER PRIMARY KEY,
    from_method_id INTEGER NOT NULL REFERENCES methods(id) ON DELETE CASCADE,
    callee_name    TEXT    NOT NULL,
    start_line     INTEGER NOT NULL,
    end_line       INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_calls_callee ON method_calls(callee_name);
";

/// Migration: v1 → v3 (adds class_refs, method_calls, imports, diagnostics).
const MIGRATE_V1_TO_V3: &str = "
CREATE TABLE IF NOT EXISTS class_refs (
    id          INTEGER PRIMARY KEY,
    from_class  INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
    target_name TEXT    NOT NULL,
    ref_kind    TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_class_refs_target ON class_refs(target_name);

CREATE TABLE IF NOT EXISTS method_calls (
    id             INTEGER PRIMARY KEY,
    from_method_id INTEGER NOT NULL REFERENCES methods(id) ON DELETE CASCADE,
    callee_name    TEXT    NOT NULL,
    start_line     INTEGER NOT NULL,
    end_line       INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_calls_callee ON method_calls(callee_name);

CREATE TABLE IF NOT EXISTS imports (
    id          INTEGER PRIMARY KEY,
    file_id     INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    import_name TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_imports_name ON imports(import_name);
CREATE INDEX IF NOT EXISTS idx_imports_file ON imports(file_id);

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
";

/// Migration: v2 → v3 (adds imports table; diagnostics was already in v2 DDL).
const MIGRATE_V2_TO_V3: &str = "
CREATE TABLE IF NOT EXISTS imports (
    id          INTEGER PRIMARY KEY,
    file_id     INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    import_name TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_imports_name ON imports(import_name);
CREATE INDEX IF NOT EXISTS idx_imports_file ON imports(file_id);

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
";

pub fn apply(conn: &Connection) -> Result<(), StorageError> {
    let version: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    match version {
        v if v == VERSION => Ok(()),
        0 => {
            conn.execute_batch(DDL_V3)?;
            conn.pragma_update(None, "user_version", VERSION)?;
            Ok(())
        }
        1 => {
            conn.execute_batch(MIGRATE_V1_TO_V3)?;
            conn.pragma_update(None, "user_version", VERSION)?;
            Ok(())
        }
        2 => {
            conn.execute_batch(MIGRATE_V2_TO_V3)?;
            conn.pragma_update(None, "user_version", VERSION)?;
            Ok(())
        }
        _ => Ok(()),
    }
}
