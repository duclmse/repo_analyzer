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
- Set up `tests/`, `tests/fixtures/java/`, `queries/java/` directories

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

Embed query files at compile time via `include_str!` from `queries/java/*.scm`.

### 5. `queries/java/` — Tree-sitter Query Files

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

Create `tests/fixtures/java/` with:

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
