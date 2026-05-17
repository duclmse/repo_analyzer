# Phase 2 — SQLite Persistence and Incremental Indexing

**Goal**: Persist the symbol index to disk; reparse only files that changed
since the last run.

**Depends on**: Phase 1 (IR types, `frontend-java` extractor, `core`
fingerprint)

**Unlocks**: Phase 3 (semantic resolution needs persistent symbol tables), Phase
5 (rules need stored metrics)

---

## Crates Introduced

| Crate     | Role                                           |
| --------- | ---------------------------------------------- |
| `storage` | SQLite schema, writer thread, persistence APIs |

## Crates Modified

| Crate | Change                                              |
| ----- | --------------------------------------------------- |
| `cli` | Add `index` subcommand; make `scan` use index cache |

---

## Task Breakdown

### 1. `storage` Crate Setup

Add dependencies: `rusqlite`, `crossbeam-channel`, `thiserror`.

Public API surface:

```rust
pub struct Repository { /* opaque */ }

pub fn open(db_path: &Path) -> Result<Repository>;
pub fn apply_batch(repo: &mut Repository, batch: Vec<FileIR>) -> Result<()>;
pub fn lookup_fingerprint(repo: &Repository, path: &str) -> Result<Option<FileFingerprint>>;
pub fn invalidate_file(repo: &mut Repository, path: &str) -> Result<()>;
pub fn high_complexity_methods(repo: &Repository, threshold: u32) -> Result<Vec<MethodRow>>;
pub fn all_file_paths(repo: &Repository) -> Result<Vec<(FileId, String)>>;
```

### 2. SQLite Schema

Apply schema from [storage.md](../storage.md) on first `open()`.

Enable WAL and performance PRAGMAs immediately after connection open:

```rust
conn.execute_batch("
    PRAGMA journal_mode = WAL;
    PRAGMA synchronous = NORMAL;
    PRAGMA temp_store = MEMORY;
    PRAGMA mmap_size = 30000000000;
    PRAGMA cache_size = -65536;
")?;
```

Schema versioning via `PRAGMA user_version`. On open:

- If `user_version == 0` → fresh DB, run full schema creation, set to `1`
- If `user_version == CURRENT` → no-op
- If `user_version < CURRENT` → run migration chain

### 3. Writer Thread

The DB connection is owned by a dedicated writer thread. Workers send
`WriterEvent` via a bounded `crossbeam` channel.

```rust
enum WriterEvent {
    Batch(Vec<FileIR>),
    Invalidate(String),   // file path
    Flush,
    Shutdown,
}
```

Writer thread loop:

```
recv event
  Batch(irs) →
    BEGIN TRANSACTION
    for ir in irs:
      upsert file row
      delete existing classes/methods for file_id (cascade handles rest)
      insert classes
      insert methods
    COMMIT
  Invalidate(path) →
    DELETE FROM files WHERE path = ?  (cascades)
  Flush → COMMIT any open transaction
  Shutdown → break
```

Use `rusqlite::Connection::prepare_cached` for all hot statements.

Batch insert methods in groups of 500 using a single prepared statement with
bound parameters — do not loop with individual inserts.

### 4. Fingerprint Comparison Logic

In the indexing pipeline (not in `storage` — this lives in `cli` or a shared
util):

```rust
pub fn classify_file(
    path: &Path,
    stored: Option<&FileFingerprint>,
) -> FileStatus {
    let meta = fs::metadata(path)?;
    let size = meta.len();
    let modified = mtime_nanos(&meta);

    match stored {
        None => FileStatus::New,
        Some(fp) if fp.size != size || fp.modified != modified => {
            // Slow path: hash to confirm actual content change
            let hash = blake3_hash_file(path)?;
            if hash == fp.hash {
                FileStatus::MetaOnly   // update mtime/size, skip reparse
            } else {
                FileStatus::Changed
            }
        }
        Some(_) => FileStatus::Unchanged,
    }
}

pub enum FileStatus { New, Changed, MetaOnly, Unchanged }
```

**Never compute BLAKE3 unless mtime or size differs.**

### 5. Incremental Indexing Pipeline

```rust
// In cli/src/commands/index.rs
pub fn run_index(repo_path: &Path, db_path: &Path) -> Result<Stats> {
    let repo = storage::open(db_path)?;
    let (tx, rx) = crossbeam_channel::bounded(256);

    // Spawn writer thread
    let writer = thread::spawn(move || writer_loop(repo, rx));

    // Walk + classify + parse in parallel
    let stats = WalkBuilder::new(repo_path)
        .build_parallel()
        .run_with(|entry| {
            if !is_java_file(&entry) { return; }
            let path = entry.path();
            let stored_fp = storage::lookup_fingerprint(&repo_snapshot, path)?;
            match classify_file(path, stored_fp.as_ref()) {
                FileStatus::Unchanged => { /* skip */ }
                FileStatus::MetaOnly  => { tx.send(WriterEvent::MetaUpdate(...)); }
                FileStatus::New | FileStatus::Changed => {
                    let bytes = mmap_file(path)?;
                    let ir = frontend_java::extract_file(path, &bytes, &queries, &mut interner)?;
                    tx.send(WriterEvent::Batch(vec![ir]));
                }
            }
        });

    tx.send(WriterEvent::Shutdown);
    writer.join()?;
    Ok(stats)
}
```

### 6. Deleted File Detection

After the walk, compare the set of discovered file paths against
`storage::all_file_paths()`. Paths in DB but not on disk →
`storage::invalidate_file(path)`.

### 7. `cli index` Subcommand

```
repo-analyzer index <repo-path> [--db <path>]
```

Default DB path: `<repo-path>/.repo-analyzer/index.db`

Output:

```
[1/3] Walking filesystem...       4823 files found
[2/3] Parsing (changed: 4823)...  0.85s
[3/3] Persisting...               0.12s

Index written to .repo-analyzer/index.db
Total: 4823 files | 1,241,005 LOC | 38,412 methods
```

Second run (warm):

```
[1/3] Walking filesystem...       4823 files found
[2/3] Parsing (changed: 1)...     0.008s
[3/3] Persisting...               0.002s

Index updated (1 file changed, 4822 unchanged)
```

### 8. `cli scan` — Use Index if Present

If `.repo-analyzer/index.db` exists in the repo, load metrics from DB instead of
re-parsing. Add `--fresh` flag to force re-parse.

---

## Test Plan

### Unit Tests (`storage` crate)

- `test_open_creates_schema`: fresh DB has all expected tables
- `test_apply_batch_roundtrip`: insert `FileIR` → query back methods, assert
  metrics match
- `test_cascade_delete`: delete file row → methods and diagnostics gone
- `test_schema_version`: open existing DB at version N, migrate to N+1 cleanly
- `test_wal_mode`: `PRAGMA journal_mode` returns `wal` after open

### Integration Tests (`tests/integration/`)

- `test_incremental_idempotent`: full index, then re-index unchanged → DB
  identical
- `test_single_file_change`: index repo, modify one fixture, re-index → only
  that file's rows updated
- `test_deleted_file`: index repo, delete fixture, re-index → file gone from DB
- `test_crash_recovery`: write batch, simulate crash (kill writer
  mid-transaction), reopen → DB valid

### Benchmarks

- `bench_cold_index_1m_loc`: index 1M LOC from scratch → < 1s
- `bench_warm_rescan_1_change`: warm rescan with 1 changed file → < 50ms
- `bench_batch_insert_10k_methods`: insert 10K method rows in one transaction →
  < 100ms

---

## Acceptance Criteria

- [ ] `repo-analyzer index` cold-indexes Spring Framework (1M LOC) in < 1s
- [ ] Warm rescan with 1 changed file completes in < 50ms
- [ ] DB survives `SIGKILL` mid-write and reopens without corruption
- [ ] `cargo test` passes including integration tests
- [ ] No DB reads in rayon worker threads — only the writer thread touches the
      connection
- [ ] BLAKE3 is not computed when mtime and size are unchanged

---

## Key Design Decisions

**Single connection on writer thread**: avoids all SQLite write locking. No
`Arc<Mutex<Connection>>` anywhere.

**Bounded channel backpressure**: channel capacity of 256 batches prevents
memory spike if parsing outpaces writes. Workers block when channel is full —
this is intentional.

**Cascade deletes**: `ON DELETE CASCADE` on all child tables means invalidation
is a single `DELETE FROM files WHERE path = ?`. No manual cleanup.

**mtime fast-path**: skip BLAKE3 on the hot path (unchanged files). BLAKE3 only
runs when mtime or size differs. On a warm rescan of 4K files with 1 change,
this means 1 hash computed instead of 4823.
