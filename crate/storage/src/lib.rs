mod query;
mod repository;
mod schema;
mod writer;

pub use query::{
    all_file_ids_and_paths, all_file_paths, class_refs_for, clear_all_diagnostics,
    clear_file_diagnostics, dependents_of, direct_subclasses, high_complexity_methods,
    implementors, imports_for_file, invalidate_file_with_deps, load_all_diagnostics,
    load_all_fingerprints, lookup_fingerprint, query_all_symbols, query_forbidden_imports,
    query_layer_violations, query_methods_by_metric, store_diagnostics, ClassRow, DiagnosticRow,
    DiagnosticWithPath, ForbiddenImportRow, LayerViolationRow, MethodMetricRow, MethodRow,
    SymbolSearchRow,
};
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
    use ra_core::{ClassId, FileFingerprint, FileId, Interner, MethodId, PackageId};
    use ra_ir::{
        ClassIR, ClassKind, ClassRef, ClassRefKind, FileIR, MethodCallSite, MethodIR,
        MethodMetrics, TextRange, Visibility,
    };
    use smallvec::SmallVec;

    fn in_memory_repo() -> Repository {
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory db");
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;",
        )
        .expect("pragmas");
        schema::apply(&conn).expect("schema");
        Repository { conn }
    }

    fn dummy_file_ir(interner: &mut Interner) -> FileIR {
        let path_sym    = interner.intern("com/example/SimpleClass.java");
        let class_name  = interner.intern("SimpleClass");
        let method_name = interner.intern("getValue");
        let pkg_sym     = interner.intern("com.example");

        let span        = TextRange { start_byte: 0, end_byte: 100, start_line: 0, end_line: 10 };
        let method_span = TextRange { start_byte: 10, end_byte: 50, start_line: 2, end_line: 5 };

        let method = MethodIR {
            id:             MethodId(0),
            class:          ClassId(0),
            name:           method_name,
            return_type:    ra_core::TypeId::default(),
            parameters:     SmallVec::new(),
            metrics: MethodMetrics {
                line_count:            3,
                cyclomatic_complexity: 2,
                cognitive_complexity:  1,
                max_nesting_depth:     1,
                parameter_count:       0,
            },
            span:           method_span,
            is_constructor: false,
            visibility:     Visibility::Public,
        };

        let class = ClassIR {
            id:         ClassId(0),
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
            id:           FileId::default(),
            path:         path_sym,
            package:      Some(PackageId(pkg_sym.0)),
            imports:      SmallVec::new(),
            classes:      vec![class],
            fingerprint:  FileFingerprint { size: 100, modified: 1000, hash: [1u8; 32] },
            class_refs:   vec![],
            method_calls: vec![],
        }
    }

    /// Build two related FileIRs: Animal (base class) and Dog (extends Animal).
    fn animal_dog_irs(interner: &mut Interner) -> (FileIR, FileIR) {
        let animal_path  = interner.intern("Animal.java");
        let animal_name  = interner.intern("Animal");
        let make_sound   = interner.intern("makeSound");
        let animal_span  = TextRange { start_byte: 0, end_byte: 200, start_line: 0, end_line: 15 };
        let ms_span      = TextRange { start_byte: 20, end_byte: 80, start_line: 3, end_line: 5 };

        let ms_method = MethodIR {
            id:             MethodId(0),
            class:          ClassId(0),
            name:           make_sound,
            return_type:    ra_core::TypeId::default(),
            parameters:     SmallVec::new(),
            metrics: MethodMetrics {
                line_count: 3, cyclomatic_complexity: 1, cognitive_complexity: 0,
                max_nesting_depth: 0, parameter_count: 0,
            },
            span:           ms_span,
            is_constructor: false,
            visibility:     Visibility::Public,
        };

        let animal_class = ClassIR {
            id:         ClassId(0),
            file:       FileId::default(),
            package:    None,
            name:       animal_name,
            kind:       ClassKind::Class,
            superclass: None,
            interfaces: SmallVec::new(),
            methods:    vec![ms_method],
            span:       animal_span,
        };

        let animal_ir = FileIR {
            id:           FileId::default(),
            path:         animal_path,
            package:      None,
            imports:      SmallVec::new(),
            classes:      vec![animal_class],
            fingerprint:  FileFingerprint { size: 200, modified: 1000, hash: [2u8; 32] },
            class_refs:   vec![],
            method_calls: vec![],
        };

        // Dog extends Animal
        let dog_path   = interner.intern("Dog.java");
        let dog_name   = interner.intern("Dog");
        let fetch_sym  = interner.intern("fetch");
        let dog_span   = TextRange { start_byte: 0, end_byte: 180, start_line: 0, end_line: 13 };
        let fetch_span = TextRange { start_byte: 30, end_byte: 70, start_line: 5, end_line: 7 };

        let fetch_method = MethodIR {
            id:             MethodId(0),
            class:          ClassId(0),
            name:           fetch_sym,
            return_type:    ra_core::TypeId::default(),
            parameters:     SmallVec::new(),
            metrics: MethodMetrics {
                line_count: 3, cyclomatic_complexity: 1, cognitive_complexity: 0,
                max_nesting_depth: 0, parameter_count: 0,
            },
            span:           fetch_span,
            is_constructor: false,
            visibility:     Visibility::Public,
        };

        let dog_class = ClassIR {
            id:         ClassId(0),
            file:       FileId::default(),
            package:    None,
            name:       dog_name,
            kind:       ClassKind::Class,
            superclass: None,
            interfaces: SmallVec::new(),
            methods:    vec![fetch_method],
            span:       dog_span,
        };

        let extends_ref = ClassRef {
            from_class:  ClassId(0),
            target_name: animal_name,
            kind:        ClassRefKind::Extends,
        };

        let make_sound_call = MethodCallSite {
            from_method: MethodId(0),
            callee_name: make_sound,
            span:        TextRange { start_byte: 35, end_byte: 55, start_line: 5, end_line: 5 },
        };

        let dog_ir = FileIR {
            id:           FileId::default(),
            path:         dog_path,
            package:      None,
            imports:      SmallVec::new(),
            classes:      vec![dog_class],
            fingerprint:  FileFingerprint { size: 180, modified: 1000, hash: [3u8; 32] },
            class_refs:   vec![extends_ref],
            method_calls: vec![make_sound_call],
        };

        (animal_ir, dog_ir)
    }

    #[test]
    fn test_open_creates_schema() {
        let repo = in_memory_repo();
        for table in &["files", "packages", "classes", "methods", "imports",
                       "diagnostics", "class_refs", "method_calls"] {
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
        )
        .expect("method query");
        assert_eq!(complexity, 2);
    }

    #[test]
    fn test_cascade_delete() {
        let mut repo = in_memory_repo();
        let mut interner = Interner::new();
        let ir = dummy_file_ir(&mut interner);

        writer::apply_batch_pub(&mut repo.conn, &[ir], &interner)
            .expect("apply_batch");

        repo.conn
            .execute(
                "DELETE FROM files WHERE path = 'com/example/SimpleClass.java'",
                [],
            )
            .expect("delete");

        let count: i64 = repo.conn
            .query_row("SELECT count(*) FROM methods", [], |r| r.get(0))
            .expect("count");
        assert_eq!(count, 0, "cascade delete should remove methods");
    }

    #[test]
    fn test_wal_mode() {
        let tmp = tempfile::NamedTempFile::new().expect("tmpfile");
        let repo = open(tmp.path()).expect("open");
        let mode: String = repo.conn
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .expect("pragma");
        assert_eq!(mode, "wal");
    }

    #[test]
    fn test_schema_version() {
        let conn = rusqlite::Connection::open_in_memory().expect("db");
        conn.pragma_update(None, "foreign_keys", 1_u32).expect("fk");
        schema::apply(&conn).expect("first apply");
        let v: u32 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .expect("ver");
        assert_eq!(v, schema::VERSION);
        schema::apply(&conn).expect("second apply (no-op)");
    }

    #[test]
    fn test_file_deps_populated() {
        let mut repo = in_memory_repo();
        let mut interner = Interner::new();
        let (animal_ir, dog_ir) = animal_dog_irs(&mut interner);

        // Animal must be inserted first so Dog's class_ref can resolve it.
        writer::apply_batch_pub(&mut repo.conn, &[animal_ir, dog_ir], &interner)
            .expect("apply_batch");

        let dep_count: i64 = repo.conn
            .query_row(
                "SELECT count(*) FROM file_deps WHERE dep_kind = 'extends'",
                [],
                |r| r.get(0),
            )
            .expect("file_deps query");
        assert_eq!(dep_count, 1, "Dog→Animal extends dep should be present");
    }

    #[test]
    fn test_hierarchy_api() {
        let mut repo = in_memory_repo();
        let mut interner = Interner::new();
        let (animal_ir, dog_ir) = animal_dog_irs(&mut interner);

        writer::apply_batch_pub(&mut repo.conn, &[animal_ir, dog_ir], &interner)
            .expect("apply_batch");

        let subs = direct_subclasses(&repo, "Animal").expect("direct_subclasses");
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].class_name, "Dog");
    }

    #[test]
    fn test_method_calls_stored() {
        let mut repo = in_memory_repo();
        let mut interner = Interner::new();
        let (animal_ir, dog_ir) = animal_dog_irs(&mut interner);

        writer::apply_batch_pub(&mut repo.conn, &[animal_ir, dog_ir], &interner)
            .expect("apply_batch");

        let call_count: i64 = repo.conn
            .query_row(
                "SELECT count(*) FROM method_calls WHERE callee_name = 'makeSound'",
                [],
                |r| r.get(0),
            )
            .expect("method_calls query");
        assert_eq!(call_count, 1, "makeSound call site should be stored");
    }

    #[test]
    fn test_dependent_invalidation() {
        let mut repo = in_memory_repo();
        let mut interner = Interner::new();
        let (animal_ir, dog_ir) = animal_dog_irs(&mut interner);

        writer::apply_batch_pub(&mut repo.conn, &[animal_ir, dog_ir], &interner)
            .expect("apply_batch");

        let deps = invalidate_file_with_deps(&mut repo, "Animal.java")
            .expect("invalidate");
        assert!(
            deps.iter().any(|p| p == "Dog.java"),
            "Dog.java should be a dependent of Animal.java; got: {deps:?}"
        );
    }

    #[test]
    fn test_schema_migration_v1_to_v3() {
        let conn = rusqlite::Connection::open_in_memory().expect("db");
        conn.execute_batch("PRAGMA foreign_keys = ON;").expect("fk");

        // Simulate a v1 schema (no class_refs / method_calls / imports / diagnostics).
        conn.execute_batch(
            "CREATE TABLE files (
                id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE,
                hash BLOB NOT NULL, size INTEGER NOT NULL, modified INTEGER NOT NULL
             );
             CREATE TABLE classes (
                id INTEGER PRIMARY KEY,
                file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
                package_id INTEGER, class_name TEXT NOT NULL, kind TEXT NOT NULL,
                superclass TEXT, start_line INTEGER NOT NULL, end_line INTEGER NOT NULL
             );
             CREATE TABLE methods (
                id INTEGER PRIMARY KEY,
                class_id INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
                method_name TEXT NOT NULL, return_type TEXT NOT NULL,
                start_line INTEGER NOT NULL, end_line INTEGER NOT NULL,
                line_count INTEGER NOT NULL, complexity INTEGER NOT NULL,
                cognitive_complexity INTEGER NOT NULL, max_nesting INTEGER NOT NULL,
                param_count INTEGER NOT NULL, visibility TEXT NOT NULL
             );",
        )
        .expect("v1 ddl");
        conn.pragma_update(None, "user_version", 1_u32).expect("set v1");

        schema::apply(&conn).expect("migrate v1→v3");

        let v: u32 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .expect("ver");
        assert_eq!(v, schema::VERSION);

        for table in &["class_refs", "method_calls", "imports", "diagnostics"] {
            let n: i64 = conn
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap_or_else(|_| panic!("{table} should exist after migration"));
            assert_eq!(n, 0);
        }
    }
}
