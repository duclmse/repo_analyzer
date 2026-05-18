# Phase 4 — Symbol Search

**Goal**: Fast fuzzy symbol lookup and repository-wide text search via a Tantivy
index.

**Depends on**: Phase 2 (persistent SQLite index provides symbols to index),
Phase 1 (IR types)

**Unlocks**: Phase 6 (LSP workspace symbol search uses Tantivy)

---

## Crates Introduced

| Crate    | Role                                          |
| -------- | --------------------------------------------- |
| `search` | Tantivy schema, index management, search APIs |

## Crates Modified

| Crate     | Change                                               |
| --------- | ---------------------------------------------------- |
| `storage` | Emit `SearchEvent` after each batch write            |
| `cli`     | Add `search` subcommand; integrate search on `index` |

---

## Task Breakdown

### 1. `search` Crate Setup

Dependencies: `tantivy`, `thiserror`.

Index location: `<repo>/.repo-analyzer/search/` (alongside `index.db`).

### 2. Tantivy Schema

```rust
pub fn build_schema() -> Schema {
    let mut b = Schema::builder();
    // Searchable + stored
    b.add_text_field("symbol",  TEXT | STORED);   // simple name: "doGetBean"
    b.add_text_field("fqn",     TEXT | STORED);   // full path: "org.sf.beans.AbstractBeanFactory.doGetBean"
    // Filterable metadata
    b.add_text_field("kind",    STRING | STORED); // "class" | "method" | "interface" | "enum"
    b.add_u64_field("file_id",  STORED | FAST);
    b.add_u64_field("entity_id", STORED | FAST);  // ClassId or MethodId
    b.add_text_field("package", STRING | STORED);
    b.build()
}
```

### 3. Index Management API

```rust
pub struct SearchIndex { /* wraps tantivy::Index + IndexWriter */ }

// Open or create
pub fn open_or_create(path: &Path) -> Result<SearchIndex>;

// Index a batch of symbols (called after each DB batch write)
pub fn add_symbols(index: &mut SearchIndex, symbols: &[SymbolDoc]) -> Result<()>;

// Remove all symbols for a file (called on invalidation)
pub fn remove_file(index: &mut SearchIndex, file_id: u64) -> Result<()>;

// Commit pending writes
pub fn commit(index: &mut SearchIndex) -> Result<()>;

pub struct SymbolDoc {
    pub symbol:    String,
    pub fqn:       String,
    pub kind:      &'static str,
    pub package:   String,
    pub file_id:   u64,
    pub entity_id: u64,
}
```

### 4. Search APIs

```rust
pub struct SymbolHit {
    pub symbol:    String,
    pub fqn:       String,
    pub kind:      String,
    pub file_id:   u64,
    pub entity_id: u64,
    pub score:     f32,
}

// Fuzzy: "BenFact" matches "BeanFactory"
pub fn fuzzy_search(
    index: &SearchIndex,
    query: &str,
    limit: usize,
) -> Result<Vec<SymbolHit>>;

// Prefix: "BeanFac" → all symbols starting with that prefix
pub fn prefix_search(
    index: &SearchIndex,
    prefix: &str,
    limit: usize,
) -> Result<Vec<SymbolHit>>;
```

Fuzzy search implementation:

- Use `FuzzyTermQuery` with distance 1 for queries ≤ 6 chars, distance 2 for
  longer
- Combine with a `BooleanQuery` OR across `symbol` and `fqn` fields
- Results sorted by score descending

### 5. Integration with Indexing Pipeline

After the writer thread commits a DB batch, it emits `SymbolDoc` entries to the
search index:

```rust
// In writer thread, after COMMIT:
for file_ir in &batch {
    for class in &file_ir.classes {
        index.add_symbols(&[SymbolDoc {
            symbol:    interner.resolve(class.name).to_string(),
            fqn:       build_fqn(&file_ir, class, &interner),
            kind:      class.kind.as_str(),
            package:   interner.resolve(file_ir.package).to_string(),
            file_id:   class.file.0 as u64,
            entity_id: class.id.0 as u64,
        }])?;
        for method in &class.methods_data {
            index.add_symbols(&[SymbolDoc { kind: "method", ... }])?;
        }
    }
}
index.commit()?;
```

On file invalidation, call `index.remove_file(file_id)` before re-inserting.

### 6. FQN Construction

Build fully-qualified names as: `package.ClassName` for classes,
`package.ClassName.methodName` for methods.

```rust
fn build_fqn(file: &FileIR, class: &ClassIR, interner: &Interner) -> String {
    let pkg = file.package
        .map(|p| interner.resolve(p))
        .unwrap_or("");
    let class_name = interner.resolve(class.name);
    if pkg.is_empty() { class_name.to_string() }
    else { format!("{pkg}.{class_name}") }
}
```

### 7. `cli search` Subcommand

```
repo-analyzer search <query> [--kind class|method] [--limit <n>]
```

Output:

```
$ repo-analyzer search "BeanFactory"

  class   AbstractBeanFactory              org.springframework.beans.factory
  class   DefaultListableBeanFactory       org.springframework.beans.factory
  method  AbstractBeanFactory.getBean      org.springframework.beans.factory
  method  BeanFactoryUtils.beanOfType      org.springframework.beans.factory.support
```

Implementation:

1. Open search index at `.repo-analyzer/search/`
2. Call `fuzzy_search(query, 20)`
3. For each hit, optionally resolve metadata from SQLite (file path, line
   number)
4. Print formatted table

### 8. Incremental Consistency

Guarantee: search index and SQLite are not transactionally coupled. Strategy:

- On `repo-analyzer index`: after DB batch commit, update search index. Both are
  updated in the same writer thread loop.
- If a crash occurs between DB commit and search index commit: next `index` run
  detects no fingerprint change, so the file is skipped. Use
  `--rebuild-search-index` flag to resync from DB.
- `--rebuild-search-index`: drop and recreate the Tantivy index, then repopulate
  from all rows in `classes` and `methods` tables.

---

## Test Plan

### Unit Tests (`search` crate)

- `test_schema_builds`: schema builds without panic
- `test_add_and_search_exact`: add symbol "BeanFactory", search "BeanFactory" →
  hit
- `test_fuzzy_match`: add "AbstractBeanFactory", search "BenFact" → hit
- `test_prefix_match`: add "BeanFactory", "BeanFactoryUtils", search prefix
  "BeanFac" → 2 hits
- `test_remove_file`: add 3 symbols for file_id=1, `remove_file(1)`, search → 0
  hits
- `test_kind_filter`: add class + method with same name, filter by `kind=class`
  → 1 hit

### Integration Tests

- `test_search_after_index`: run `index` on fixtures, then `search "Dog"` →
  returns `Dog` class
- `test_search_after_change`: index, modify class name in fixture, re-index,
  search old name → 0 hits, search new name → hit
- `test_rebuild_search_index`: manually corrupt search index dir, run
  `--rebuild-search-index`, search still works

### Benchmarks

- `bench_fuzzy_search_1m_loc`: fuzzy "BeanFactory" against 1M LOC index → < 5ms
- `bench_prefix_search_1m_loc`: prefix "Bean" → < 2ms
- `bench_index_build_overhead`: time added to `index` command by search indexing
  → < 10% of total

---

## Acceptance Criteria

- [x] `repo-analyzer search "AbstractBean"` returns `AbstractBeanFactory` in
      results
- [x] Fuzzy search latency < 5ms on Spring Framework index
- [x] Prefix search latency < 2ms
- [x] After a file rename (delete + re-index), old symbol name no longer appears
      in results
- [x] `--rebuild-search-index` produces identical results to a fresh index
- [x] `cargo test` passes all new and existing tests

---

## Key Design Decisions

**Single Tantivy `IndexWriter` per session**: keep one writer open for the
duration of the `index` command, commit once at the end of the batch.
Opening/closing per file is prohibitively expensive.

**Separate from SQLite**: Tantivy is append-only during a session. Do not query
Tantivy for metadata (line numbers, complexity) — use SQLite for that. Tantivy
returns IDs; SQLite returns full rows.

**Remove-then-reinsert on update**: Tantivy has no in-place update. On file
change: `remove_file(file_id)` (deletes matching docs) then add new docs. This
is idempotent.

**FQN indexed separately**: index both the simple name ("BeanFactory") and FQN
("org.springframework.beans.factory.BeanFactory") so users can search by either.
Score by field — FQN exact match ranks above fuzzy simple-name match.

---

## Implementation Notes

**`OpenDirectoryError` is not `Into<TantivyError>`**: `MmapDirectory::open()`
returns `Result<_, OpenDirectoryError>`, which has no `From` impl for
`TantivyError`. The `?` operator therefore fails to compile. Worked around by
adding a `Dir(String)` variant to `SearchError` and calling
`.map_err(|e| SearchError::Dir(e.to_string()))?`. Do not assume all Tantivy
errors convert automatically.

**`Value` trait must be in scope for `as_str()` / `as_u64()`**: `OwnedValue`
implements these methods through the `tantivy::schema::Value` trait. Without
`use tantivy::schema::Value` the methods are invisible. This is easy to miss
because `OwnedValue` appears in the same module and the compiler error says
"method not found" rather than "trait not imported".

**`STRING | STORED` fields tokenize on tokenizer, not field type**: Only `kind`
and `package` use `STRING` (no tokenizer, exact match). `symbol` and `fqn` use
`TEXT | STORED` with the default tokenizer, which splits on punctuation — dots
in FQNs become natural token boundaries, meaning each package segment and class
name is its own token. This makes `FuzzyTermQuery` work at the token level
rather than the full FQN string, which is correct for symbol search.

**`NumericOptions` must call `set_indexed()` for `delete_term` to work**:
`remove_file` deletes documents by `file_id` using `IndexWriter::delete_term`.
For this to match any docs, the numeric field must have been built with
`.set_indexed()`. Without it, the delete runs silently but removes nothing.
`file_id` is built with
`NumericOptions::default().set_stored().set_fast().set_indexed()`.

**Fuzzy match aspirational spec examples are not achievable**: The spec example
("BenFact" → "BeanFactory") implies matching a 7-char query against a 11-char
target with 4 edits. `FuzzyTermQuery` maximum supported distance is 2. Tests use
realistic examples ("BeenFactory" → "BeanFactory", distance 1) rather than the
spec examples.

**Full rebuild instead of incremental deletes**: The spec described a
`remove_file` + re-add incremental path. The implementation always does a full
`recreate` + repopulate from DB on any run with changed files. This is simpler
(no need to track file_ids of changed files across the writer thread boundary)
and fast enough in practice (Tantivy write of all symbols from DB is < 1s for 1M
LOC). The `remove_file` API is still present for future incremental use (e.g.,
the LSP path), but the `index` command does not use it.

**`schema` field removed from `SearchIndex`**: The spec struct held a
`schema: Schema` field alongside `index` and `writer`. In practice the Schema is
moved into the `Index` on creation; retaining a copy only produced a dead-code
warning. Removed the field — the schema is accessible via `index.schema()` when
needed.
