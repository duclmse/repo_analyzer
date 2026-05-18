# Phase 3 — Semantic-Lite Resolution

**Goal**: Track cross-file relationships — inheritance, imports, method call
sites — enabling dependency-aware incremental invalidation.

**Depends on**: Phase 2 (persistent index, writer thread, file fingerprints)

**Unlocks**: Phase 5 (semantic rules need import/inheritance data), Phase 6 (LSP
goto-definition needs symbol resolution)

---

## Crates Modified

| Crate           | Change                                                       |
| --------------- | ------------------------------------------------------------ |
| `ir`            | Add `ClassRef`, `MethodCall`, `ImportRef` to `FileIR`        |
| `frontend-java` | Extract inheritance targets, method call sites, import names |
| `storage`       | Add `file_deps`, `method_calls` tables; class hierarchy APIs |
| `cli`           | Add `graph` subcommand                                       |

---

## What "Semantic-Lite" Means

This phase does **name-based** resolution only. There is no type inference, no
overload resolution, and no generics erasure tracking.

| Operation                        | Supported   | Approach                              |
| -------------------------------- | ----------- | ------------------------------------- |
| Resolve `extends Foo` → `Foo`    | Yes         | Name lookup in `classes` table        |
| Resolve `implements Bar` → `Bar` | Yes         | Name lookup                           |
| Resolve `import com.foo.Bar`     | Yes         | Direct storage lookup                 |
| Resolve method call `obj.doIt()` | Approximate | Name-only, no receiver type inference |
| Generics: `List<Foo>` → `Foo`    | No          | Erased to base name only              |
| Overload resolution              | No          | All methods with matching name        |

---

## Task Breakdown

### 1. Extend `ir` Types

Add to `FileIR`:

```rust
pub struct FileIR {
    // ... existing fields ...
    pub class_refs:   Vec<ClassRef>,     // extends / implements targets
    pub method_calls: Vec<MethodCallSite>,
}
```

New types:

```rust
pub struct ClassRef {
    pub from_class: ClassId,
    pub target_name: SymbolId,   // unresolved — just the name as written
    pub kind: ClassRefKind,
}

pub enum ClassRefKind { Extends, Implements }

pub struct MethodCallSite {
    pub from_method: MethodId,
    pub callee_name: SymbolId,   // method name only
    pub span: TextRange,
}
```

### 2. Extend `frontend-java` Extraction

**Inheritance extraction** (extend `classes.scm`):

```scheme
(class_declaration
  superclass: (superclass (type_identifier) @extends.name)?
  interfaces: (super_interfaces
    (type_list (type_identifier) @implements.name)*)?)
```

**Method call extraction** (new `calls.scm`):

```scheme
(method_invocation
  name: (identifier) @call.name) @call.site
```

Note: we capture the method name only. Receiver type resolution is out of scope.

Update `extract_file` to populate `class_refs` and `method_calls` in `FileIR`.

### 3. Extend `storage` Schema

Add tables:

```sql
-- cross-file dependency tracking
CREATE TABLE file_deps (
    file_id    INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    depends_on INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    dep_kind   TEXT    NOT NULL,   -- 'import' | 'extends' | 'implements'
    PRIMARY KEY (file_id, depends_on, dep_kind)
);

-- method call sites (approximate, name-only)
CREATE TABLE method_calls (
    id             INTEGER PRIMARY KEY,
    from_method_id INTEGER NOT NULL REFERENCES methods(id) ON DELETE CASCADE,
    callee_name    TEXT    NOT NULL,
    start_line     INTEGER NOT NULL,
    end_line       INTEGER NOT NULL
);
CREATE INDEX idx_calls_callee ON method_calls(callee_name);
```

Populate `file_deps` during batch apply:

1. For each `import com.foo.Bar` in `FileIR.imports`:
   - Look up `Bar` in `classes` table → get `file_id`
   - Insert `(current_file_id, resolved_file_id, 'import')`
2. For each `ClassRef` with `Extends`/`Implements`:
   - Look up target name in `classes` → get `file_id`
   - Insert dependency row

Unresolved names (not found in DB) are silently skipped — they may be external
dependencies.

### 4. Dependency-Aware Incremental Invalidation

Extend `invalidate_file` in `storage`:

```rust
pub fn invalidate_file_with_deps(
    repo: &mut Repository,
    path: &str,
) -> Result<Vec<String>> {  // returns paths of dependent files to re-evaluate
    let file_id = get_file_id(repo, path)?;

    // Find all files that depend on this one
    let dependents = query_dependents(repo, file_id)?;

    // Delete this file (cascades to symbols, deps)
    delete_file(repo, file_id)?;

    // Return dependent paths for re-evaluation (not full reparse)
    Ok(dependents)
}
```

**Re-evaluation** (not reparse): for dependent files, re-run rules against
existing stored IR — no need to re-parse the source unless the dependent file
itself also changed.

### 5. Class Hierarchy APIs

Expose from `storage`:

```rust
// Direct subclasses of a class name
pub fn direct_subclasses(repo: &Repository, class_name: &str) -> Result<Vec<ClassRow>>;

// All classes implementing an interface
pub fn implementors(repo: &Repository, interface_name: &str) -> Result<Vec<ClassRow>>;

// Full import chain for a file
pub fn imports_for_file(repo: &Repository, file_id: FileId) -> Result<Vec<String>>;

// Files that depend on a given file
pub fn dependents_of(repo: &Repository, file_id: FileId) -> Result<Vec<FileId>>;
```

### 6. `cli graph` Subcommand

```
repo-analyzer graph <class-name> [--depth <n>]
```

Output (text):

```
AbstractBeanFactory
  extends: BeanFactory (interface)  → src/BeanFactory.java
  implements: Aware                 → src/Aware.java
  subclasses:
    DefaultListableBeanFactory      → src/DefaultListableBeanFactory.java
    StaticApplicationContext        → src/StaticApplicationContext.java
```

Optional: `--format dot` for Graphviz output.

---

## Test Plan

### Fixtures

Add to `tests/fixtures/java/`:

| File                  | Purpose                                         |
| --------------------- | ----------------------------------------------- |
| `Animal.java`         | Base class with methods                         |
| `Dog.java`            | Extends `Animal`, adds methods                  |
| `Flyable.java`        | Interface                                       |
| `Bird.java`           | Extends `Animal`, implements `Flyable`          |
| `CrossFileCall.java`  | Calls methods defined in `Animal`               |
| `ExternalImport.java` | Imports `java.util.List` (external, unresolved) |

### Unit Tests

- `test_inheritance_extracted`: `Dog.java` →
  `ClassRef { target: "Animal", kind: Extends }`
- `test_interface_extracted`: `Bird.java` → two `ClassRef` entries
- `test_method_calls_extracted`: `CrossFileCall.java` → call sites with correct
  names
- `test_external_import_no_panic`: `ExternalImport.java` resolves without error
  even though `List` is not in DB

### Integration Tests

- `test_file_deps_populated`: after indexing fixtures, `file_deps` has row
  `(Dog.java → Animal.java, extends)`
- `test_dependent_invalidation`: invalidate `Animal.java` → `dependents_of`
  returns `Dog.java` and `Bird.java`
- `test_hierarchy_api`: `direct_subclasses("Animal")` returns `["Dog", "Bird"]`
- `test_unresolved_deps_silently_skipped`: index repo where base class is
  external → no error, no phantom row

### Benchmark

- `bench_dependency_resolution_1m_loc`: build full `file_deps` for Spring
  Framework → assert time < 500ms added overhead on top of Phase 2 baseline

---

## Acceptance Criteria

- [x] `Dog extends Animal` creates a `file_deps` row linking the two files
- [x] Invalidating `Animal.java` returns `["Dog.java", "Bird.java"]` as
      dependents
- [x] `cli graph Animal` displays inheritance tree correctly
- [x] External unresolved names (e.g. `java.lang.Object`) do not cause errors
- [x] `cargo test` passes all new and existing tests

---

## Key Design Decisions

**Name-only resolution**: do not attempt to resolve generic type parameters or
qualified names across packages in this phase. Store `target_name` as the simple
identifier. A class named `Foo` and a class named `com.example.Foo` are the same
lookup target if the simple name matches — precision is sacrificed for
simplicity.

**One-hop dependency propagation**: when file A changes, mark direct dependents
for re-evaluation. Do not recurse transitively in V1. Transitive closure is
deferred.

**Populate `file_deps` in the writer thread**: dependency resolution (looking up
class names in the DB) happens during the writer thread's batch apply, not in
rayon workers. This avoids read-during-write races and keeps workers pure
producers.

**Skip unresolvable names silently**: many names will be external library
classes. Failing on unresolved names would make the tool unusable on any real
project.

---

## Implementation Notes

> Recorded during Phase 3 implementation.

### `class_refs` table added to schema — spec only mentioned `file_deps`

The spec describes `file_deps` for file-level dependency tracking and asks for
`direct_subclasses` / `implementors` APIs. `file_deps` stores only
`(file_id, depends_on, dep_kind)` — no class name — so it cannot answer
class-level hierarchy queries. Solution: added a `class_refs` table
`(from_class, target_name, ref_kind)` referencing the `classes` table. The
hierarchy APIs join `class_refs` directly. `file_deps` is still populated
(from class_refs and imports) for incremental invalidation. Both tables
cascade-delete when a file row is deleted.

### Schema bumped to VERSION 2; v1→v2 migration creates two tables

`schema.rs` was at VERSION 1. VERSION 2 adds `class_refs` and `method_calls`
tables. A single migration path (v1 → v2) runs `CREATE TABLE IF NOT EXISTS`
for both new tables and their indexes, then updates `user_version`. Fresh
databases go directly to v2.

### Two-pass batch insert: collect id maps in pass 1, resolve deps in pass 2

`apply_batch` needed to insert `class_refs` rows (which reference DB class
rowids) and resolve those refs to `file_deps` entries (which require looking
up the target class's `file_id`). Solution: pass 1 inserts all files/classes/
methods and collects `HashMap<ClassId.0 → db_class_id>` and
`HashMap<MethodId.0 → db_method_id>` per IR. Pass 2 iterates over those maps
to insert `class_refs`, resolve `file_deps`, and insert `method_calls`. All
within a single transaction, so pass-2 lookups see the freshly inserted rows.

### `prepare_cached` in pass-2 method_calls loop

The `method_calls` insert statement is retrieved from the statement cache on
each outer loop iteration (one per FileIR). This is efficient: `prepare_cached`
returns an existing compiled statement on subsequent calls rather than
recompiling, and the `CachedStatement` is returned to the cache on drop.

### `invalidate_file_with_deps` must drop the prepared statement before `execute`

`invalidate_file_with_deps` queries dependent paths via a prepared `stmt`, then
deletes the file. The borrow on `repo.conn` held by `stmt` must be released
before the `execute` call. Solved with `drop(stmt)` between query and delete.

### `collect_class_rows` helper requires materialisation before `stmt` drops

`direct_subclasses` and `implementors` pass `MappedRows<'_>` to a shared
helper `collect_class_rows`. The `MappedRows` borrows the statement, and the
statement must outlive the rows iteration. Binding `rows` before passing to the
helper — rather than using the return value directly as a tail expression —
ensures `stmt` stays alive while the helper collects results. (The compiler
cannot see through the function boundary in the tail-expression position.)
