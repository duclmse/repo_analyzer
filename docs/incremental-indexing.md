# Incremental Indexing

## Goal

Re-index only the files that changed since the last scan.
Avoid full-repository rescans on every invocation.

## Fingerprinting

Every indexed file is stored with a `FileFingerprint`:

```rust
pub struct FileFingerprint {
    pub size:     u64,
    pub modified: u64,      // mtime as Unix timestamp (nanoseconds)
    pub hash:     [u8; 32], // BLAKE3 of file content
}
```

**Fast path**: if `size` and `modified` match the stored record, skip hashing.
**Slow path**: if either differs, compute BLAKE3 and compare. If hash matches, update mtime/size only (no re-parse). If hash differs, invalidate and re-parse.

## Pipeline

### Full Initial Scan

```
Walk filesystem (ignore crate, parallel)
    ↓
For each .java file:
    mmap → compute fingerprint
    → store in DB
    → parse → extract IR
    → batch IR events to writer thread
```

### Incremental Rescan

```
Walk filesystem (parallel)
    ↓
For each .java file:
    compare fingerprint against DB
    ↓ changed?
    invalidate → reparse → extract IR
    ↓ new file?
    parse → extract IR
    ↓ deleted file?
    remove from DB (cascade)
```

## Invalidation Scope

| Event                        | Invalidated Scope                                |
|------------------------------|--------------------------------------------------|
| File content changed         | All symbols in that file                         |
| File deleted                 | All symbols in that file (cascade delete)        |
| Import added/removed         | Files that import the changed class              |
| Superclass changed           | Direct subclasses                                |
| Interface list changed       | Implementing classes                             |

Cross-file invalidation is bounded: we do NOT recursively propagate beyond one hop in V1.
Full transitive invalidation is deferred to a later phase.

## Dependency Tracking

The `file_deps` table records inter-file dependencies discovered during parsing:

```sql
-- file A imports something defined in file B
INSERT INTO file_deps (file_id, depends_on, dep_kind) VALUES (A, B, 'import');
```

On invalidation of file B, query:
```sql
SELECT file_id FROM file_deps WHERE depends_on = B;
```
and mark those files for re-evaluation (metrics + rules, not full reparse unless their own content changed).

## Incremental Rule Evaluation

After re-parsing a changed file:
1. Delete existing diagnostics for that file.
2. Re-run all rules against the new IR.
3. Re-insert new diagnostics.

Rules are stateless per-file; no cross-file rule state in V1.

## Incremental Tantivy Update

After DB update for a changed file:
1. Delete documents with matching `file_id` from Tantivy index.
2. Re-add new symbol documents.
3. Commit the index writer.

Tantivy `IndexWriter` is kept open for the duration of a batch and committed once at the end.

## Consistency Guarantee

- DB and Tantivy are not transactionally coupled. If a crash occurs between them, the next scan re-detects the file as changed (fingerprint mismatch for Tantivy-only) and re-indexes.
- SQLite WAL mode ensures DB is consistent on restart.
- Tantivy index is rebuilt from DB on detected inconsistency (controlled by a `--rebuild-search-index` flag).

## Writer Thread Protocol

```
main thread / rayon workers
    ↓ IR batches via crossbeam channel
writer thread
    ↓ BEGIN TRANSACTION
    ↓ batch insert (prepared statements)
    ↓ COMMIT
    ↓ Tantivy writer.add_document(...)
    (repeat until channel empty)
    ↓ writer.commit()
```

Channel backpressure: bounded channel size prevents unbounded memory growth when parsing outpaces writes.
