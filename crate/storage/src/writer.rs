use std::collections::HashMap;

use crossbeam_channel::Receiver;
use ra_core::{Interner, PackageId, SymbolId};
use ra_ir::{ClassKind, ClassRefKind, FileIR, MethodIR, Visibility};
use rusqlite::Connection;

use crate::{Repository, StorageError};

pub enum WriterEvent {
    /// Parse result for one file, plus the interner that was used to build it.
    Batch(Vec<FileIR>, Interner),
    /// Update mtime/size only — content is unchanged (hash already matches).
    MetaUpdate { path: String, size: u64, modified: u64 },
    /// Remove a file and all its children (cascade).
    Invalidate(String),
    Shutdown,
}

/// Run the writer thread. Takes ownership of `repo` (and its Connection).
/// Returns Ok(()) when Shutdown is received or channel closes, Err on first DB failure.
pub fn writer_loop(
    mut repo: Repository,
    rx: Receiver<WriterEvent>,
) -> Result<(), StorageError> {
    for event in rx {
        match event {
            WriterEvent::Batch(irs, interner) => {
                apply_batch(&mut repo.conn, &irs, &interner)?;
            }
            WriterEvent::MetaUpdate { path, size, modified } => {
                repo.conn.execute(
                    "UPDATE files SET size = ?2, modified = ?3 WHERE path = ?1",
                    rusqlite::params![path, size as i64, modified as i64],
                )?;
            }
            WriterEvent::Invalidate(path) => {
                repo.conn.execute(
                    "DELETE FROM files WHERE path = ?1",
                    [&path],
                )?;
            }
            WriterEvent::Shutdown => break,
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn apply_batch_pub(
    conn: &mut Connection,
    irs: &[FileIR],
    interner: &Interner,
) -> Result<(), StorageError> {
    apply_batch(conn, irs, interner)
}

/// Holds the DB rowid mappings gathered during pass 1, needed in pass 2.
struct FileInsertResult {
    file_id:       i64,
    /// Maps file-local ClassId.0 → DB class rowid.
    class_id_map:  HashMap<u32, i64>,
    /// Maps file-local MethodId.0 → DB method rowid.
    method_id_map: HashMap<u32, i64>,
}

fn apply_batch(
    conn: &mut Connection,
    irs: &[FileIR],
    interner: &Interner,
) -> Result<(), StorageError> {
    let tx = conn.transaction()?;

    // ── Pass 1: insert files / classes / methods ──────────────────────────────
    let mut results: Vec<FileInsertResult> = Vec::with_capacity(irs.len());

    for ir in irs {
        let path = interner.resolve(ir.path).unwrap_or("");
        let fp   = &ir.fingerprint;

        // Delete old row (cascades to classes → methods → refs/calls).
        tx.execute("DELETE FROM files WHERE path = ?1", [path])?;

        tx.execute(
            "INSERT INTO files (path, hash, size, modified) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![path, &fp.hash as &[u8], fp.size as i64, fp.modified as i64],
        )?;
        let file_id = tx.last_insert_rowid();

        let package_id = upsert_package(&tx, ir.package, interner)?;

        let mut class_id_map:  HashMap<u32, i64> = HashMap::new();
        let mut method_id_map: HashMap<u32, i64> = HashMap::new();

        for class in &ir.classes {
            let class_name = interner.resolve(class.name).unwrap_or("");
            let kind_str   = kind_to_str(class.kind);

            tx.execute(
                "INSERT INTO classes
                 (file_id, package_id, class_name, kind, superclass, start_line, end_line)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![
                    file_id, package_id, class_name, kind_str,
                    None::<&str>,
                    class.span.start_line, class.span.end_line,
                ],
            )?;
            let db_class_id = tx.last_insert_rowid();
            class_id_map.insert(class.id.0, db_class_id);

            insert_methods(&tx, db_class_id, &class.methods, interner, &mut method_id_map)?;
        }

        results.push(FileInsertResult { file_id, class_id_map, method_id_map });
    }

    // ── Pass 2: resolve class_refs → class_refs table + file_deps; insert method_calls ──
    for (ir, res) in irs.iter().zip(results.iter()) {
        // Insert class-level extends/implements refs.
        for cref in &ir.class_refs {
            let db_class_id = match res.class_id_map.get(&cref.from_class.0) {
                Some(&id) => id,
                None => continue,
            };
            let target = interner.resolve(cref.target_name).unwrap_or("");
            let kind_str = match cref.kind {
                ClassRefKind::Extends    => "extends",
                ClassRefKind::Implements => "implements",
            };

            tx.execute(
                "INSERT INTO class_refs (from_class, target_name, ref_kind) VALUES (?1, ?2, ?3)",
                rusqlite::params![db_class_id, target, kind_str],
            )?;

            // Resolve target to a file_id and insert file_dep (best-effort).
            let dep_file: rusqlite::Result<i64> = tx.query_row(
                "SELECT file_id FROM classes WHERE class_name = ?1 LIMIT 1",
                [target],
                |r| r.get(0),
            );
            if let Ok(dep_file_id) = dep_file {
                tx.execute(
                    "INSERT OR IGNORE INTO file_deps (file_id, depends_on, dep_kind) VALUES (?1,?2,?3)",
                    rusqlite::params![res.file_id, dep_file_id, kind_str],
                )?;
            }
        }

        // Persist raw import strings and build import-based file_deps.
        let mut imp_stmt = tx.prepare_cached(
            "INSERT INTO imports (file_id, import_name) VALUES (?1, ?2)",
        )?;
        for &import_sym in &ir.imports {
            let import_str  = interner.resolve(import_sym).unwrap_or("");
            if import_str.is_empty() { continue; }
            imp_stmt.execute(rusqlite::params![res.file_id, import_str])?;

            let simple_name = import_str.split('.').next_back().unwrap_or("");
            if simple_name.is_empty() || simple_name == "*" {
                continue;
            }
            let dep_file: rusqlite::Result<i64> = tx.query_row(
                "SELECT file_id FROM classes WHERE class_name = ?1 LIMIT 1",
                [simple_name],
                |r| r.get(0),
            );
            if let Ok(dep_file_id) = dep_file {
                tx.execute(
                    "INSERT OR IGNORE INTO file_deps (file_id, depends_on, dep_kind) VALUES (?1,?2,?3)",
                    rusqlite::params![res.file_id, dep_file_id, "import"],
                )?;
            }
        }
        drop(imp_stmt);

        // Insert method call sites.
        let mut stmt = tx.prepare_cached(
            "INSERT INTO method_calls (from_method_id, callee_name, start_line, end_line)
             VALUES (?1, ?2, ?3, ?4)",
        )?;
        for call in &ir.method_calls {
            let db_method_id = match res.method_id_map.get(&call.from_method.0) {
                Some(&id) => id,
                None => continue,
            };
            let callee = interner.resolve(call.callee_name).unwrap_or("");
            stmt.execute(rusqlite::params![
                db_method_id, callee,
                call.span.start_line, call.span.end_line,
            ])?;
        }
    }

    tx.commit()?;
    Ok(())
}

fn upsert_package(
    conn: &Connection,
    pkg: Option<PackageId>,
    interner: &Interner,
) -> Result<Option<i64>, StorageError> {
    let pkg_id = match pkg {
        None    => return Ok(None),
        Some(p) => p,
    };
    let name = match interner.resolve(SymbolId(pkg_id.0)) {
        Some(s) => s,
        None    => return Ok(None),
    };
    conn.execute(
        "INSERT OR IGNORE INTO packages (name) VALUES (?1)",
        [name],
    )?;
    let id: i64 = conn.query_row(
        "SELECT id FROM packages WHERE name = ?1",
        [name],
        |r| r.get(0),
    )?;
    Ok(Some(id))
}

fn insert_methods(
    conn: &Connection,
    class_id: i64,
    methods: &[MethodIR],
    interner: &Interner,
    method_id_map: &mut HashMap<u32, i64>,
) -> Result<(), StorageError> {
    let mut stmt = conn.prepare_cached(
        "INSERT INTO methods
         (class_id, method_name, return_type, start_line, end_line,
          line_count, complexity, cognitive_complexity, max_nesting,
          param_count, visibility)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
    )?;

    for m in methods {
        let name = interner.resolve(m.name).unwrap_or("");
        let vis  = visibility_to_str(m.visibility);
        let met  = &m.metrics;
        stmt.execute(rusqlite::params![
            class_id, name, "",
            m.span.start_line, m.span.end_line,
            met.line_count, met.cyclomatic_complexity, met.cognitive_complexity,
            met.max_nesting_depth, met.parameter_count, vis,
        ])?;
        let db_method_id = conn.last_insert_rowid();
        method_id_map.insert(m.id.0, db_method_id);
    }
    Ok(())
}

fn kind_to_str(k: ClassKind) -> &'static str {
    match k {
        ClassKind::Class      => "class",
        ClassKind::Interface  => "interface",
        ClassKind::Enum       => "enum",
        ClassKind::Record     => "record",
        ClassKind::Annotation => "annotation",
    }
}

fn visibility_to_str(v: Visibility) -> &'static str {
    match v {
        Visibility::Public    => "public",
        Visibility::Protected => "protected",
        Visibility::Package   => "package",
        Visibility::Private   => "private",
    }
}
