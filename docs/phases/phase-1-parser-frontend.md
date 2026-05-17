# Phase 1 — Parser Frontend and Metrics

**Goal**: Scan a Java repository, extract method-level metrics, display results
via CLI.

**Depends on**: nothing (this is the foundation)

**Unlocks**: Phase 2 (storage needs IR types), Phase 4 (search needs symbols)

---

## Crates Introduced

| Crate             | Role                                             |
| ----------------- | ------------------------------------------------ |
| `core`            | Shared primitives: IDs, error types, fingerprint |
| `ir`              | IR struct definitions                            |
| `frontend-common` | mmap reader, query registry                      |
| `frontend-java`   | Java tree-sitter parse + IR extraction           |
| `cli`             | `scan` subcommand                                |

---

## Task Breakdown

### 1. Workspace Bootstrap

- Create `Cargo.toml` workspace with all crate members listed
- Add `rust-toolchain.toml` pinning stable channel
- Set up `crate/tests/`, `crate/tests/fixtures/java/`, `crate/queries/java/` directories

### 2. `core` Crate

Implement:

```rust
// Newtype IDs — all Copy + Eq + Hash
pub struct FileId(u32);
pub struct ClassId(u32);
pub struct MethodId(u32);
pub struct SymbolId(u32);   // interned string handle
pub struct TypeId(u32);
pub struct PackageId(u32);

// File change detection
pub struct FileFingerprint {
    pub size:     u64,
    pub modified: u64,
    pub hash:     [u8; 32],
}

// Error type (thiserror)
#[derive(thiserror::Error, Debug)]
pub enum CoreError { ... }
```

String interning via `string-interner`:

```rust
pub struct Interner(StringInterner<DefaultBackend>);
impl Interner {
    pub fn intern(&mut self, s: &str) -> SymbolId;
    pub fn resolve(&self, id: SymbolId) -> &str;
}
```

### 3. `ir` Crate

Implement all IR structs from [ir.md](../ir.md):

- `FileIR`, `ClassIR`, `MethodIR`
- `MethodMetrics`, `TextRange`, `Diagnostic`
- `ClassKind`, `Visibility`, `Severity` enums

No logic — pure data definitions. `serde` derives on all structs.

### 4. `frontend-common` Crate

**mmap reader:**

```rust
pub fn mmap_file(path: &Path) -> Result<Mmap>;
```

**Query registry:**

```rust
pub struct QueryRegistry {
    pub java: JavaQuerySet,
}
impl QueryRegistry {
    pub fn load() -> Result<Self>;  // compiles all .scm files once
}
```

Embed query files at compile time via `include_str!` from `crate/queries/java/*.scm`.

### 5. `crate/queries/java/` — Tree-sitter Query Files

Write `.scm` files as defined in [query-engine.md](../query-engine.md):

- `classes.scm` — class/interface/enum/record declarations
- `methods.scm` — method and constructor declarations
- `imports.scm` — import statements
- `complexity.scm` — all complexity-contributing nodes

Validate each query compiles against the Java grammar in a unit test.

### 6. `frontend-java` Crate

**Parser ownership**: each call to `extract_file` creates or reuses a
thread-local `Parser`.

```rust
pub fn extract_file(
    path: &Path,
    bytes: &[u8],
    queries: &JavaQuerySet,
    interner: &mut Interner,
) -> Result<FileIR>;
```

Extraction pipeline per file:

1. `parser.parse(bytes, None)` → `Tree`
2. Run `imports.scm` → populate `FileIR.imports`
3. Run `classes.scm` → for each class match:
   - Intern class name → `ClassId`
   - Run `methods.scm` scoped to class body → for each method:
     - Intern method name
     - Run `complexity.scm` scoped to method body → count captures →
       `MethodMetrics`
     - Compute `line_count` from `TextRange`
     - Build `MethodIR`
   - Build `ClassIR`
4. Drop `Tree` immediately after extraction
5. Return `FileIR`

**Cyclomatic complexity**: count of complexity captures + 1.

**Cognitive complexity**: weighted count — nesting depth multiplies each
structural keyword. Track current nesting depth during capture iteration.

**Cognitive complexity rules:**

- `if`, `for`, `while`, `do`, `catch`, `switch` at nesting depth N → add N+1
- `&&`, `||` → add 1 flat (no nesting multiplier)
- Nested lambdas increment nesting depth

### 7. `cli` — `scan` Subcommand

```
repo-analyzer scan <path> [--threshold <n>] [--top <n>]
```

Implementation:

1. Walk `<path>` with `ignore::WalkBuilder` (parallel, respects `.gitignore`)
2. Filter `.java` files
3. `rayon::par_iter` over file paths:
   - mmap file
   - compute `FileFingerprint` (size + mtime only at this stage)
   - call `frontend_java::extract_file`
4. Collect all `FileIR` into memory
5. Print table: top-N methods by complexity, violation count, total LOC

Output format:

```
Scanned 4823 files | 1,241,005 LOC in 0.87s

Top complex methods:
  AbstractBeanFactory.doGetBean    complexity=34  nesting=8  path:412
  AnnotationUtils.findAnnotation   complexity=28  nesting=6  path:201

Violations (complexity > 15): 47 methods
```

---

## Test Plan

### Fixtures

Create `crate/tests/fixtures/java/` with:

| File                    | Purpose                                   |
| ----------------------- | ----------------------------------------- |
| `SimpleClass.java`      | Basic class + method, sanity check        |
| `ComplexMethod.java`    | Method with known complexity=18           |
| `NestedClasses.java`    | Inner classes, anonymous classes          |
| `Generics.java`         | Generic types, bounded wildcards          |
| `Lambdas.java`          | Lambda expressions, method references     |
| `Annotations.java`      | Custom annotation definitions and usage   |
| `EmptyCatch.java`       | Empty catch blocks (for later rule tests) |
| `MalformedPartial.java` | Syntax errors — parser must not panic     |
| `Enums.java`            | Enum with methods                         |
| `Records.java`          | Java 16+ record types                     |

### Unit Tests

- `test_query_compiles`: each `.scm` file compiles against Java grammar
- `test_simple_class`: `extract_file(SimpleClass.java)` → expected class/method
  counts
- `test_complexity_known`: `ComplexMethod.java` → complexity == 18
- `test_nested_classes`: `NestedClasses.java` → inner classes appear as
  `ClassIR`
- `test_generics_no_panic`: `Generics.java` extracts without error
- `test_malformed_no_panic`: `MalformedPartial.java` returns `Ok` with partial
  IR or `Err`, never panics

### Benchmark

`benches/parse_throughput.rs` using `criterion`:

- Parse Spring Framework subset (100K LOC) → assert < 200ms

---

## Acceptance Criteria

- [ ] `repo-analyzer scan ./spring-framework` completes in < 200ms for 100K LOC
- [ ] Cyclomatic complexity matches manual count for `ComplexMethod.java`
- [ ] All fixture files parse without panic
- [ ] `cargo test` passes with zero failures
- [ ] No `String` fields in `MethodIR` or `ClassIR` — only IDs
- [ ] Tree-sitter `Tree` is dropped before `extract_file` returns

---

## Key Design Decisions

**Thread-local parser**: `tree_sitter::Parser` is not `Send`. Use
`thread_local!` in the rayon worker closure so each thread owns one parser
instance across files.

**Interner per-file then merge**: each rayon worker uses a local `Interner`;
after collection, merge into a global interner in the main thread. Avoids
locking during hot parse loop.

**Cognitive complexity via depth stack**: maintain a `u8` depth counter during
capture iteration. When entering a method body, push 0. Increment on each
structural keyword capture. Track `&&`/`||` separately. This avoids recursive
traversal.

---

## Implementation Notes

> Recorded during Phase 1 implementation. Deviations from spec and
> discovered constraints are captured here for future phases.

### Node name correction: `conditional_expression` → `ternary_expression`

tree-sitter-java 0.21 names the ternary operator `ternary_expression`, not
`conditional_expression`. The complexity query was updated accordingly. Verified
by `test_query_compiles`.

### `find_child_by_kind` must avoid cursor + `.find()` pattern

The idiomatic `node.children(&mut cursor).find(...)` pattern fails to compile
when the function returns a `Node<'a>`: the borrow checker cannot verify that
the returned node outlives the local cursor. Fixed by iterating with
`node.child(i)` (index-based, cursor-free). `Node<'tree>` is `Copy` so passing
by value costs nothing.

### `unsafe_code` workspace lint: `"forbid"` → `"deny"`

`frontend-common` needs one `unsafe` block for `memmap2::MmapOptions::map()`.
With `"forbid"` at workspace level, crate-level `#![allow(unsafe_code)]` is
silently rejected. Changed workspace lint to `"deny"` so the `#![allow]` in
`frontend-common/src/lib.rs` takes effect. All other crates remain `deny`
through workspace inheritance.

### Inner-class method filtering via direct-parent check

When `methods.scm` is run scoped to a class body, it still matches methods
inside nested inner classes (they are descendants of the body node). Fix: after
extracting a method match, check `decl.parent().id() == body.id()`. Methods
whose direct parent is not the immediate class body are skipped.

### `&&` / `||` not counted in Phase 1

Counting logical operators requires detecting them as `binary_expression` nodes
with specific operator children — more query complexity than warranted at this
stage. Phase 1 complexity counts are therefore slightly lower than the
McCabe/SonarQube definitions. Noted in the `compute_complexity` doc comment.

### `QueryRegistry` not extracted to `frontend-common`

The spec listed a `QueryRegistry` in `frontend-common`. During implementation
it was cleaner to embed all five queries directly in `JavaQuerySet` inside
`frontend-java` (using `include_str!` at compile time). `frontend-common`
remains a thin mmap utility crate. A multi-language registry can be introduced
in Phase 5 (Kotlin/Scala) if needed.

### CLI uses `walkdir` instead of `ignore::WalkBuilder`

`ignore` (used by ripgrep) adds `.gitignore` support but pulls in a heavier
dependency tree. Phase 1 uses `walkdir` for simplicity. `.gitignore` awareness
can be layered in Phase 2 when the scan command gains config file support.

### `FileId::default()` placeholder throughout Phase 1

All `ClassIR.file` and `FileIR.id` fields are set to `FileId::default()` (0).
Real IDs are assigned by the storage layer (Phase 2) when files are inserted
into SQLite. This is intentional and documented via comments at every call site.

### Per-worker interner, no merge needed for Phase 1 scan

The `scan` CLI command builds a fresh `Interner` per rayon worker, resolves
symbol names to `&str` before building the display `MethodRow`, and discards
the interner. No global merge step is required because Phase 1 only displays
results; it does not persist IR. A global interner merge strategy will be
required in Phase 2 when writing to SQLite.
