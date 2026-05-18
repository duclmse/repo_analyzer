mod query;
mod repository;
mod schema;
mod writer;

pub use query::{all_file_paths, high_complexity_methods, load_all_fingerprints,
                lookup_fingerprint, MethodRow};
pub use repository::{open, Repository};
pub use writer::{writer_loop, WriterEvent};

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[source] std::io::Error),
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use ra_core::{FileFingerprint, FileId, Interner, PackageId};
    use ra_ir::{ClassIR, ClassKind, FileIR, MethodIR, MethodMetrics, TextRange, Visibility};
    use smallvec::SmallVec;

    fn in_memory_repo() -> Repository {
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory db");
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;",
        ).expect("pragmas");
        schema::apply(&conn).expect("schema");
        Repository { conn }
    }

    fn dummy_file_ir(interner: &mut Interner) -> FileIR {
        let path_sym     = interner.intern("com/example/SimpleClass.java");
        let class_name   = interner.intern("SimpleClass");
        let method_name  = interner.intern("getValue");
        let pkg_sym      = interner.intern("com.example");

        let span = TextRange { start_byte: 0, end_byte: 100, start_line: 0, end_line: 10 };
        let method_span = TextRange { start_byte: 10, end_byte: 50, start_line: 2, end_line: 5 };

        let method = MethodIR {
            id:           ra_core::MethodId(0),
            class:        ra_core::ClassId(0),
            name:         method_name,
            return_type:  ra_core::TypeId::default(),
            parameters:   SmallVec::new(),
            metrics: MethodMetrics {
                line_count:             3,
                cyclomatic_complexity:  2,
                cognitive_complexity:   1,
                max_nesting_depth:      1,
                parameter_count:        0,
            },
            span:          method_span,
            is_constructor: false,
            visibility:    Visibility::Public,
        };

        let class = ClassIR {
            id:         ra_core::ClassId(0),
            file:       FileId::default(),
            package:    Some(PackageId(interner.intern("com.example").0)),
            name:       class_name,
            kind:       ClassKind::Class,
            superclass: None,
            interfaces: SmallVec::new(),
            methods:    vec![method],
            span,
        };

        FileIR {
            id:      FileId::default(),
            path:    path_sym,
            package: Some(PackageId(pkg_sym.0)),
            imports: SmallVec::new(),
            classes: vec![class],
            fingerprint: FileFingerprint { size: 100, modified: 1000, hash: [1u8; 32] },
        }
    }

    #[test]
    fn test_open_creates_schema() {
        let repo = in_memory_repo();
        // Query each table to confirm it exists.
        for table in &["files", "packages", "classes", "methods", "diagnostics"] {
            let n: i64 = repo.conn
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .expect(table);
            assert_eq!(n, 0);
        }
    }

    #[test]
    fn test_apply_batch_roundtrip() {
        let mut repo = in_memory_repo();
        let mut interner = Interner::new();
        let ir = dummy_file_ir(&mut interner);

        writer::apply_batch_pub(&mut repo.conn, &[ir], &interner)
            .expect("apply_batch");

        let complexity: i64 = repo.conn.query_row(
            "SELECT complexity FROM methods WHERE method_name = 'getValue'",
            [],
            |r| r.get(0),
        ).expect("method query");
        assert_eq!(complexity, 2);
    }

    #[test]
    fn test_cascade_delete() {
        let mut repo = in_memory_repo();
        let mut interner = Interner::new();
        let ir = dummy_file_ir(&mut interner);

        writer::apply_batch_pub(&mut repo.conn, &[ir], &interner)
            .expect("apply_batch");

        repo.conn.execute(
            "DELETE FROM files WHERE path = 'com/example/SimpleClass.java'",
            [],
        ).expect("delete");

        let count: i64 = repo.conn.query_row(
            "SELECT count(*) FROM methods", [], |r| r.get(0),
        ).expect("count");
        assert_eq!(count, 0, "cascade delete should remove methods");
    }

    #[test]
    fn test_wal_mode() {
        let tmp = tempfile::NamedTempFile::new().expect("tmpfile");
        let repo = open(tmp.path()).expect("open");
        let mode: String = repo.conn.pragma_query_value(None, "journal_mode", |r| r.get(0))
            .expect("pragma");
        assert_eq!(mode, "wal");
    }

    #[test]
    fn test_schema_version() {
        let conn = rusqlite::Connection::open_in_memory().expect("db");
        conn.pragma_update(None, "foreign_keys", 1_u32).expect("fk");
        schema::apply(&conn).expect("first apply");
        let v: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).expect("ver");
        assert_eq!(v, schema::VERSION);
        // Second apply must be a no-op.
        schema::apply(&conn).expect("second apply");
    }
}
