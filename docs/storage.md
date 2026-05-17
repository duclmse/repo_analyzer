# Storage

The `storage` crate owns all SQLite interactions. No other crate writes to the database directly.

## Architecture

```
IR producers (frontend workers)
    ↓ IR batch events (channel)
Single DB writer thread
    ↓ prepared statements + batch inserts
SQLite (WAL mode)
```

The single-writer model avoids SQLite write contention and simplifies transaction management.

## SQLite Configuration

Applied once at DB open:

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA temp_store = MEMORY;
PRAGMA mmap_size = 30000000000;
PRAGMA cache_size = -65536;  -- 64MB page cache
```

## Schema

### files

```sql
CREATE TABLE files (
    id       INTEGER PRIMARY KEY,
    path     TEXT    NOT NULL UNIQUE,
    hash     BLOB    NOT NULL,        -- 32-byte BLAKE3
    size     INTEGER NOT NULL,
    modified INTEGER NOT NULL
);
```

### packages

```sql
CREATE TABLE packages (
    id   INTEGER PRIMARY KEY,
    name TEXT    NOT NULL UNIQUE
);
```

### classes

```sql
CREATE TABLE classes (
    id           INTEGER PRIMARY KEY,
    file_id      INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    package_id   INTEGER REFERENCES packages(id),
    class_name   TEXT    NOT NULL,
    kind         TEXT    NOT NULL,    -- 'class'|'interface'|'enum'|'record'|'annotation'
    superclass   TEXT,
    start_line   INTEGER NOT NULL,
    end_line     INTEGER NOT NULL
);
CREATE INDEX idx_classes_file    ON classes(file_id);
CREATE INDEX idx_classes_name    ON classes(class_name);
```

### methods

```sql
CREATE TABLE methods (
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
CREATE INDEX idx_methods_class  ON methods(class_id);
CREATE INDEX idx_methods_name   ON methods(method_name);
CREATE INDEX idx_methods_complexity ON methods(complexity);
```

### references

```sql
CREATE TABLE symbol_refs (
    id            INTEGER PRIMARY KEY,
    source_method INTEGER NOT NULL REFERENCES methods(id) ON DELETE CASCADE,
    target_symbol TEXT    NOT NULL,
    ref_kind      TEXT    NOT NULL   -- 'call'|'type'|'import'
);
CREATE INDEX idx_refs_target ON symbol_refs(target_symbol);
```

### diagnostics

```sql
CREATE TABLE diagnostics (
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
CREATE INDEX idx_diagnostics_file ON diagnostics(file_id);
CREATE INDEX idx_diagnostics_rule ON diagnostics(rule_id);
```

## Incremental Invalidation

When a file changes (fingerprint mismatch):

1. `DELETE FROM files WHERE path = ?` — cascades to classes, methods, refs, diagnostics
2. Re-insert file row with new fingerprint
3. Re-insert all extracted IR for the file
4. Re-run rule engine for the file

The cascade delete policy means no manual cleanup of child rows is needed.

## Invalidation Propagation

Track cross-file dependencies for broader invalidation:

| Change                   | Invalidates                        |
|--------------------------|------------------------------------|
| File content changed     | All symbols in that file           |
| Import added/removed     | Dependent files (via import graph) |
| Class hierarchy changed  | Subclasses                         |

Dependency tracking table:

```sql
CREATE TABLE file_deps (
    file_id    INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    depends_on INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    dep_kind   TEXT    NOT NULL,  -- 'import'|'extends'|'implements'
    PRIMARY KEY (file_id, depends_on, dep_kind)
);
```

## Migration Policy

- Schema version tracked in `PRAGMA user_version`.
- Each migration is a numbered Rust function applied in order at startup.
- Migrations that change IR-persisted columns require a full index rebuild.
- Breaking schema changes increment the major schema version; a rebuild is triggered automatically.

## APIs Exposed by `storage` Crate

```rust
// Open or create a repository DB
pub fn open(path: &Path) -> Result<Repository>;

// Incremental update: persist a batch of FileIR
pub fn apply_batch(repo: &mut Repository, batch: Vec<FileIR>) -> Result<()>;

// Invalidate a file and return affected file IDs
pub fn invalidate_file(repo: &mut Repository, path: &Path) -> Result<Vec<FileId>>;

// Lookup
pub fn lookup_class(repo: &Repository, name: &str) -> Result<Vec<ClassRow>>;
pub fn lookup_methods_by_class(repo: &Repository, class_id: ClassId) -> Result<Vec<MethodRow>>;
pub fn high_complexity_methods(repo: &Repository, threshold: u32) -> Result<Vec<MethodRow>>;
pub fn diagnostics_for_file(repo: &Repository, file_id: FileId) -> Result<Vec<DiagnosticRow>>;
```

## Crate Boundaries

`storage` MUST NOT:
- Parse source files or CST nodes
- Evaluate rule logic
- Import `frontend-java` or `frontend-common`
