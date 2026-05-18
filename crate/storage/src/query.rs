use std::collections::HashMap;
use ra_core::{FileFingerprint, FileId};
use crate::{Repository, StorageError};

/// Read-only view returned by complexity queries.
pub struct MethodRow {
    pub file_path:   String,
    pub class_name:  String,
    pub method_name: String,
    pub cyclomatic:  u32,
    pub cognitive:   u32,
    pub max_nesting: u8,
    pub line_count:  u32,
    pub start_line:  u32,
    pub end_line:    u32,
    pub visibility:  String,
}

/// Read-only view returned by class hierarchy queries.
pub struct ClassRow {
    pub file_path:  String,
    pub class_name: String,
    pub kind:       String,
}

/// Returns the stored fingerprint for a single file path, if any.
pub fn lookup_fingerprint(
    repo: &Repository,
    path: &str,
) -> Result<Option<FileFingerprint>, StorageError> {
    let result = repo.conn.query_row(
        "SELECT hash, size, modified FROM files WHERE path = ?1",
        [path],
        |r| {
            let hash_bytes: Vec<u8> = r.get(0)?;
            let size:     i64       = r.get(1)?;
            let modified: i64       = r.get(2)?;
            Ok((hash_bytes, size as u64, modified as u64))
        },
    );
    match result {
        Ok((bytes, size, modified)) => {
            let mut hash = [0u8; 32];
            let len = bytes.len().min(32);
            hash[..len].copy_from_slice(&bytes[..len]);
            Ok(Some(FileFingerprint { size, modified, hash }))
        }
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(StorageError::Db(e)),
    }
}

/// Load all stored fingerprints in a single query. Used by the index command
/// to seed the in-memory map before the parallel walk — keeps rayon workers
/// off the DB connection entirely.
pub fn load_all_fingerprints(
    repo: &Repository,
) -> Result<HashMap<String, FileFingerprint>, StorageError> {
    let mut stmt = repo.conn.prepare(
        "SELECT path, hash, size, modified FROM files",
    )?;
    let rows = stmt.query_map([], |r| {
        let path:   String  = r.get(0)?;
        let bytes:  Vec<u8> = r.get(1)?;
        let size:   i64     = r.get(2)?;
        let mtime:  i64     = r.get(3)?;
        Ok((path, bytes, size as u64, mtime as u64))
    })?;

    let mut map = HashMap::new();
    for row in rows {
        let (path, bytes, size, modified) = row?;
        let mut hash = [0u8; 32];
        let len = bytes.len().min(32);
        hash[..len].copy_from_slice(&bytes[..len]);
        map.insert(path, FileFingerprint { size, modified, hash });
    }
    Ok(map)
}

/// Returns all methods at or above `threshold` cyclomatic complexity, ordered
/// by complexity descending.
pub fn high_complexity_methods(
    repo: &Repository,
    threshold: u32,
) -> Result<Vec<MethodRow>, StorageError> {
    let mut stmt = repo.conn.prepare(
        "SELECT f.path, c.class_name, m.method_name,
                m.complexity, m.cognitive_complexity, m.max_nesting,
                m.line_count, m.start_line, m.end_line, m.visibility
         FROM methods m
         JOIN classes c ON c.id = m.class_id
         JOIN files   f ON f.id = c.file_id
         WHERE m.complexity >= ?1
         ORDER BY m.complexity DESC",
    )?;
    let rows = stmt.query_map([threshold], |r| {
        Ok(MethodRow {
            file_path:   r.get(0)?,
            class_name:  r.get(1)?,
            method_name: r.get(2)?,
            cyclomatic:  r.get::<_, i64>(3)? as u32,
            cognitive:   r.get::<_, i64>(4)? as u32,
            max_nesting: r.get::<_, i64>(5)? as u8,
            line_count:  r.get::<_, i64>(6)? as u32,
            start_line:  r.get::<_, i64>(7)? as u32,
            end_line:    r.get::<_, i64>(8)? as u32,
            visibility:  r.get(9)?,
        })
    })?;

    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// All (FileId, path) pairs stored in the DB. Used for deleted-file detection.
pub fn all_file_paths(repo: &Repository) -> Result<Vec<(FileId, String)>, StorageError> {
    let mut stmt = repo.conn.prepare("SELECT id, path FROM files")?;
    let rows = stmt.query_map([], |r| {
        let id: i64      = r.get(0)?;
        let path: String = r.get(1)?;
        Ok((FileId(id as u32), path))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

// ── Hierarchy APIs ────────────────────────────────────────────────────────────

/// Returns all classes that directly extend `class_name`.
pub fn direct_subclasses(
    repo: &Repository,
    class_name: &str,
) -> Result<Vec<ClassRow>, StorageError> {
    let mut stmt = repo.conn.prepare(
        "SELECT f.path, c.class_name, c.kind
         FROM class_refs cr
         JOIN classes c ON c.id = cr.from_class
         JOIN files   f ON f.id = c.file_id
         WHERE cr.target_name = ?1 AND cr.ref_kind = 'extends'",
    )?;
    let rows = stmt.query_map([class_name], map_class_row)?;
    collect_class_rows(rows)
}

/// Returns all classes that directly implement `interface_name`.
pub fn implementors(
    repo: &Repository,
    interface_name: &str,
) -> Result<Vec<ClassRow>, StorageError> {
    let mut stmt = repo.conn.prepare(
        "SELECT f.path, c.class_name, c.kind
         FROM class_refs cr
         JOIN classes c ON c.id = cr.from_class
         JOIN files   f ON f.id = c.file_id
         WHERE cr.target_name = ?1 AND cr.ref_kind = 'implements'",
    )?;
    let rows = stmt.query_map([interface_name], map_class_row)?;
    collect_class_rows(rows)
}

/// Returns the target names that `file_id` imports (resolved to file paths
/// of matching classes). Unresolvable imports are excluded.
pub fn imports_for_file(
    repo: &Repository,
    file_id: FileId,
) -> Result<Vec<String>, StorageError> {
    let mut stmt = repo.conn.prepare(
        "SELECT f.path
         FROM file_deps fd
         JOIN files f ON f.id = fd.depends_on
         WHERE fd.file_id = ?1 AND fd.dep_kind = 'import'",
    )?;
    let rows = stmt.query_map([file_id.0 as i64], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Returns all file IDs that directly depend on (import / extend / implement)
/// the given `file_id`.
pub fn dependents_of(
    repo: &Repository,
    file_id: FileId,
) -> Result<Vec<FileId>, StorageError> {
    let mut stmt = repo.conn.prepare(
        "SELECT DISTINCT file_id FROM file_deps WHERE depends_on = ?1",
    )?;
    let rows = stmt.query_map([file_id.0 as i64], |r| {
        Ok(FileId(r.get::<_, i64>(0)? as u32))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Delete a file and return the paths of files that depended on it, so the
/// caller can schedule them for re-evaluation.
pub fn invalidate_file_with_deps(
    repo: &mut Repository,
    path: &str,
) -> Result<Vec<String>, StorageError> {
    let file_id: rusqlite::Result<i64> = repo.conn.query_row(
        "SELECT id FROM files WHERE path = ?1",
        [path],
        |r| r.get(0),
    );
    let file_id = match file_id {
        Ok(id) => id,
        Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(vec![]),
        Err(e) => return Err(StorageError::Db(e)),
    };

    // Collect dependent file paths before deleting.
    let mut stmt = repo.conn.prepare(
        "SELECT f.path FROM file_deps fd JOIN files f ON f.id = fd.file_id WHERE fd.depends_on = ?1",
    )?;
    let rows = stmt.query_map([file_id], |r| r.get::<_, String>(0))?;
    let mut dependents = Vec::new();
    for row in rows {
        dependents.push(row?);
    }
    drop(stmt);

    repo.conn.execute("DELETE FROM files WHERE id = ?1", [file_id])?;
    Ok(dependents)
}

/// Returns extends/implements refs for a class queried by name.
/// Each entry is `(target_name, ref_kind)`.
pub fn class_refs_for(
    repo: &Repository,
    class_name: &str,
) -> Result<Vec<(String, String)>, StorageError> {
    let mut stmt = repo.conn.prepare(
        "SELECT cr.target_name, cr.ref_kind
         FROM class_refs cr
         JOIN classes c ON c.id = cr.from_class
         WHERE c.class_name = ?1",
    )?;
    let rows = stmt.query_map([class_name], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

// ── Symbol search data ────────────────────────────────────────────────────────

/// All data needed to build a Tantivy symbol document, returned in bulk for
/// search index population after a DB batch write or rebuild.
pub struct SymbolSearchRow {
    pub symbol:    String,
    pub fqn:       String,
    pub kind:      String,
    pub package:   String,
    pub file_id:   u64,
    pub entity_id: u64,
}

/// Query every class and method from the DB and return the data needed to
/// build Tantivy `SymbolDoc`s. Used by the CLI's search-index population step.
pub fn query_all_symbols(repo: &Repository) -> Result<Vec<SymbolSearchRow>, StorageError> {
    let mut rows: Vec<SymbolSearchRow> = Vec::new();

    // Classes
    let mut stmt = repo.conn.prepare(
        "SELECT c.class_name, c.kind, c.id, f.id, COALESCE(p.name, '')
         FROM classes c
         JOIN files f ON f.id = c.file_id
         LEFT JOIN packages p ON p.id = c.package_id",
    )?;
    let class_rows = stmt.query_map([], |r| {
        let name:    String = r.get(0)?;
        let kind:    String = r.get(1)?;
        let cid:     i64    = r.get(2)?;
        let fid:     i64    = r.get(3)?;
        let pkg:     String = r.get(4)?;
        Ok((name, kind, cid as u64, fid as u64, pkg))
    })?;
    for row in class_rows {
        let (name, kind, cid, fid, pkg) = row?;
        let fqn = if pkg.is_empty() {
            name.clone()
        } else {
            format!("{pkg}.{name}")
        };
        rows.push(SymbolSearchRow {
            symbol:    name,
            fqn,
            kind,
            package:   pkg,
            file_id:   fid,
            entity_id: cid,
        });
    }
    drop(stmt);

    // Methods
    let mut stmt = repo.conn.prepare(
        "SELECT m.method_name, m.id, c.class_name, f.id, COALESCE(p.name, '')
         FROM methods m
         JOIN classes c ON c.id = m.class_id
         JOIN files f ON f.id = c.file_id
         LEFT JOIN packages p ON p.id = c.package_id",
    )?;
    let method_rows = stmt.query_map([], |r| {
        let mname:  String = r.get(0)?;
        let mid:    i64    = r.get(1)?;
        let cname:  String = r.get(2)?;
        let fid:    i64    = r.get(3)?;
        let pkg:    String = r.get(4)?;
        Ok((mname, mid as u64, cname, fid as u64, pkg))
    })?;
    for row in method_rows {
        let (mname, mid, cname, fid, pkg) = row?;
        let fqn = if pkg.is_empty() {
            format!("{cname}.{mname}")
        } else {
            format!("{pkg}.{cname}.{mname}")
        };
        rows.push(SymbolSearchRow {
            symbol:    mname,
            fqn,
            kind:      "method".to_owned(),
            package:   pkg,
            file_id:   fid,
            entity_id: mid,
        });
    }

    Ok(rows)
}

// ── Rule evaluation query APIs ────────────────────────────────────────────────

/// A method row returned by metric-threshold queries.
pub struct MethodMetricRow {
    pub file_id:      i64,
    pub file_path:    String,
    pub class_name:   String,
    pub method_name:  String,
    pub start_line:   u32,
    pub end_line:     u32,
    pub metric_value: i64,
}

/// Query methods whose value for `db_col` satisfies `op_str threshold`.
///
/// `db_col` must be one of: `complexity`, `cognitive_complexity`, `line_count`,
/// `param_count`, `max_nesting`. `op_str` must be one of `>`, `>=`, `<`, `<=`,
/// `=`, `!=`. Both are validated by the rules crate before calling here.
pub fn query_methods_by_metric(
    repo: &Repository,
    db_col: &str,
    op_str: &str,
    threshold: i64,
) -> Result<Vec<MethodMetricRow>, StorageError> {
    let sql = format!(
        "SELECT f.id, f.path, c.class_name, m.method_name,
                m.start_line, m.end_line, m.{db_col}
         FROM methods m
         JOIN classes c ON c.id = m.class_id
         JOIN files   f ON f.id = c.file_id
         WHERE m.{db_col} {op_str} ?1
         ORDER BY m.{db_col} DESC"
    );
    let mut stmt = repo.conn.prepare(&sql)?;
    let rows = stmt.query_map([threshold], |r| {
        Ok(MethodMetricRow {
            file_id:      r.get::<_, i64>(0)?,
            file_path:    r.get(1)?,
            class_name:   r.get(2)?,
            method_name:  r.get(3)?,
            start_line:   r.get::<_, i64>(4)? as u32,
            end_line:     r.get::<_, i64>(5)? as u32,
            metric_value: r.get(6)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows { out.push(row?); }
    Ok(out)
}

/// A raw import string violation returned by forbidden-import queries.
pub struct ForbiddenImportRow {
    pub file_id:     i64,
    pub file_path:   String,
    pub import_name: String,
}

/// Query all imports that match the SQL LIKE `pattern` (caller converts glob `*` → `%`).
pub fn query_forbidden_imports(
    repo: &Repository,
    pattern: &str,
) -> Result<Vec<ForbiddenImportRow>, StorageError> {
    let mut stmt = repo.conn.prepare(
        "SELECT i.file_id, f.path, i.import_name
         FROM imports i
         JOIN files f ON f.id = i.file_id
         WHERE i.import_name LIKE ?1 ESCAPE '\\'",
    )?;
    let rows = stmt.query_map([pattern], |r| {
        Ok(ForbiddenImportRow {
            file_id:     r.get(0)?,
            file_path:   r.get(1)?,
            import_name: r.get(2)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows { out.push(row?); }
    Ok(out)
}

/// A layer-violation row: a file in `from_pkg_pattern` that depends on a file in `to_pkg_pattern`.
pub struct LayerViolationRow {
    pub file_id:      i64,
    pub file_path:    String,
    pub dep_file_path: String,
}

/// Query file_deps where the source package matches `from_pat` and the target
/// package matches `to_pat`. Patterns use SQL LIKE syntax (`%` wildcard).
pub fn query_layer_violations(
    repo: &Repository,
    from_pat: &str,
    to_pat:   &str,
) -> Result<Vec<LayerViolationRow>, StorageError> {
    let mut stmt = repo.conn.prepare(
        "SELECT DISTINCT f.id, f.path, dep.path
         FROM file_deps fd
         JOIN files    f   ON fd.file_id    = f.id
         JOIN classes  c   ON c.file_id     = f.id
         JOIN packages p   ON p.id          = c.package_id
         JOIN files    dep ON fd.depends_on  = dep.id
         JOIN classes  dc  ON dc.file_id    = dep.id
         JOIN packages dp  ON dp.id         = dc.package_id
         WHERE p.name LIKE ?1 ESCAPE '\\' AND dp.name LIKE ?2 ESCAPE '\\'",
    )?;
    let rows = stmt.query_map(rusqlite::params![from_pat, to_pat], |r| {
        Ok(LayerViolationRow {
            file_id:       r.get(0)?,
            file_path:     r.get(1)?,
            dep_file_path: r.get(2)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows { out.push(row?); }
    Ok(out)
}

/// Returns `(db_rowid, absolute_path)` for every file in the DB.
pub fn all_file_ids_and_paths(repo: &Repository) -> Result<Vec<(i64, String)>, StorageError> {
    let mut stmt = repo.conn.prepare("SELECT id, path FROM files")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = Vec::new();
    for row in rows { out.push(row?); }
    Ok(out)
}

// ── Diagnostic persistence ────────────────────────────────────────────────────

/// A diagnostic row ready to be written to the DB.
pub struct DiagnosticRow {
    pub file_id:    i64,
    pub rule_id:    String,
    pub severity:   String,
    pub start_line: u32,
    pub end_line:   u32,
    pub start_byte: u32,
    pub end_byte:   u32,
    pub message:    String,
}

/// A diagnostic row joined with file path for reading/export.
pub struct DiagnosticWithPath {
    pub file_path:  String,
    pub rule_id:    String,
    pub severity:   String,
    pub start_line: u32,
    pub end_line:   u32,
    pub start_byte: u32,
    pub end_byte:   u32,
    pub message:    String,
}

/// Delete every diagnostic row (called before a fresh check run).
pub fn clear_all_diagnostics(repo: &Repository) -> Result<(), StorageError> {
    repo.conn.execute("DELETE FROM diagnostics", [])?;
    Ok(())
}

/// Delete diagnostics for a single file (used for incremental re-checks by the LSP).
pub fn clear_file_diagnostics(repo: &Repository, file_id: i64) -> Result<(), StorageError> {
    repo.conn.execute("DELETE FROM diagnostics WHERE file_id = ?1", [file_id])?;
    Ok(())
}

/// Persist a batch of diagnostics in a single transaction.
pub fn store_diagnostics(repo: &Repository, rows: &[DiagnosticRow]) -> Result<(), StorageError> {
    let mut stmt = repo.conn.prepare_cached(
        "INSERT INTO diagnostics
         (file_id, rule_id, severity, start_line, end_line, start_byte, end_byte, message)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
    )?;
    for d in rows {
        stmt.execute(rusqlite::params![
            d.file_id, d.rule_id, d.severity,
            d.start_line, d.end_line, d.start_byte, d.end_byte,
            d.message,
        ])?;
    }
    Ok(())
}

/// Load all diagnostics joined with their file path.
pub fn load_all_diagnostics(repo: &Repository) -> Result<Vec<DiagnosticWithPath>, StorageError> {
    let mut stmt = repo.conn.prepare(
        "SELECT f.path, d.rule_id, d.severity,
                d.start_line, d.end_line, d.start_byte, d.end_byte, d.message
         FROM diagnostics d
         JOIN files f ON f.id = d.file_id
         ORDER BY f.path, d.start_line",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(DiagnosticWithPath {
            file_path:  r.get(0)?,
            rule_id:    r.get(1)?,
            severity:   r.get(2)?,
            start_line: r.get::<_, i64>(3)? as u32,
            end_line:   r.get::<_, i64>(4)? as u32,
            start_byte: r.get::<_, i64>(5)? as u32,
            end_byte:   r.get::<_, i64>(6)? as u32,
            message:    r.get(7)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows { out.push(row?); }
    Ok(out)
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn map_class_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ClassRow> {
    Ok(ClassRow {
        file_path:  r.get(0)?,
        class_name: r.get(1)?,
        kind:       r.get(2)?,
    })
}

fn collect_class_rows(
    rows: rusqlite::MappedRows<'_, impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<ClassRow>>,
) -> Result<Vec<ClassRow>, StorageError> {
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
