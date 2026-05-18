use crossbeam_channel::Receiver;
use ra_core::{Interner, PackageId, SymbolId};
use ra_ir::{ClassKind, FileIR, Visibility};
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
/// Returns Ok(()) when Shutdown is received, Err on the first DB failure.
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

fn apply_batch(
    conn: &mut Connection,
    irs: &[FileIR],
    interner: &Interner,
) -> Result<(), StorageError> {
    let tx = conn.transaction()?;

    for ir in irs {
        let path = interner.resolve(ir.path).unwrap_or("");
        let fp = &ir.fingerprint;

        // Delete old row (cascades to classes → methods → diagnostics/refs).
        tx.execute("DELETE FROM files WHERE path = ?1", [path])?;

        // Insert fresh file row.
        tx.execute(
            "INSERT INTO files (path, hash, size, modified) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![path, &fp.hash as &[u8], fp.size as i64, fp.modified as i64],
        )?;
        let file_id = tx.last_insert_rowid();

        // Resolve and upsert package.
        let package_id = upsert_package(&tx, ir.package, interner)?;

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
            let class_id = tx.last_insert_rowid();

            insert_methods(&tx, class_id, &class.methods, interner)?;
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
        None => return Ok(None),
        Some(p) => p,
    };
    let name = match interner.resolve(SymbolId(pkg_id.0)) {
        Some(s) => s,
        None => return Ok(None),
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
    methods: &[ra_ir::MethodIR],
    interner: &Interner,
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
