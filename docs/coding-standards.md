# Coding Standards

## Engineering Philosophy

- Performance-oriented but maintainable.
- Avoid premature generalization. Three similar implementations beat one over-abstracted one.
- Explicit ownership preferred over reference-counted indirection.
- Prefer data-oriented design: structures of arrays over arrays of structures where cache matters.
- Minimize allocations. Prefer stack, arenas, interning, and compact IDs.
- Avoid unnecessary async. Use rayon for CPU-bound work; blocking IO is fine.
- No hidden magic. No macro-generated behavior that obscures data flow.
- Prefer simple, deterministic pipelines over event-driven or reactive systems.
- APIs must be stable and composable across crate boundaries.
- Incremental-first: every design decision should preserve incremental update capability.
- Profile before optimizing.

## Approved Crates

| Crate            | Purpose                              |
|------------------|--------------------------------------|
| `tree-sitter`    | Parsing                              |
| `tree-sitter-java` | Java grammar                       |
| `rayon`          | Work-stealing parallelism            |
| `memmap2`        | Memory-mapped file reads             |
| `rusqlite`       | SQLite storage                       |
| `tantivy`        | Full-text / fuzzy symbol search      |
| `serde`          | Serialization framework              |
| `rmp-serde`      | MessagePack serialization            |
| `smallvec`       | Stack-allocated small vectors        |
| `hashbrown`      | Fast hash maps                       |
| `parking_lot`    | Efficient mutexes / RwLocks          |
| `ignore`         | Filesystem walking with .gitignore   |
| `blake3`         | Content hashing / fingerprinting     |
| `string-interner`| Symbol interning                     |
| `thiserror`      | Library error types                  |
| `anyhow`         | Application-level error handling     |
| `crossbeam-channel` | Writer thread communication       |
| `tracing`        | Structured logging and spans         |

## Discouraged Crates

| Crate         | Reason                                          |
|---------------|-------------------------------------------------|
| `tokio`       | Avoid async unless networking is introduced     |
| `diesel`      | Heavy ORM; use `rusqlite` directly              |
| `sqlx`        | Async-first; adds async runtime for no gain     |
| Any `proc-macro` heavy crate | Slows compilation, obscures behavior |

Before adding a new dependency: check if an approved crate covers the need. If not, document why.

## Error Handling

- Library crates (`ir`, `storage`, `search`, `rules`, `frontend-java`): use `thiserror`.
- Application crates (`cli`): use `anyhow`.
- Never panic except on truly unrecoverable state (e.g., corrupted DB that cannot be opened).
- Errors must preserve context: use `.context("while parsing file {path}")` or `#[error("...{0}...")]`.
- No `unwrap()` in library code. Use `?` or explicit error handling.
- `expect()` is acceptable only for invariants that cannot fail if the code is correct (e.g., compiled query indexing).

## Logging and Observability

Use `tracing` throughout:

```rust
// Span per file parse
let _span = tracing::info_span!("parse_file", path = %path.display()).entered();

// Structured event
tracing::debug!(file = %path.display(), symbols = ir.classes.len(), "extracted IR");

// Timing spans for benchmarking hooks
tracing::info_span!("index_batch", files = batch.len()).in_scope(|| { ... });
```

Log levels:
- `ERROR`: unrecoverable failures
- `WARN`: recoverable issues (skipped unparseable file, etc.)
- `INFO`: per-batch progress, indexing completion
- `DEBUG`: per-file events
- `TRACE`: query execution, capture details

Do not log to stdout in library crates. Use `tracing`. CLI configures the subscriber.

## API Design Rules

- Use integer IDs (`FileId`, `ClassId`, `MethodId`) not strings across crate boundaries.
- Immutable IR objects after construction.
- Builder patterns only when a struct has more than ~5 optional fields; otherwise use struct literals.
- Explicit lifetimes preferred over hidden borrows.
- No global mutable state. Pass context explicitly.
- APIs must be incremental-safe: callers must be able to call them with partial data.

## Concurrency Rules

| Workload         | Mechanism                        |
|------------------|----------------------------------|
| CPU-bound parsing | `rayon::par_iter`               |
| DB writes        | Single dedicated writer thread   |
| Shared read data | `Arc<T>` or `Arc<RwLock<T>>`    |
| Async            | Not used (no async runtime)      |

Each rayon worker owns its own `tree_sitter::Parser`. Never share parsers across threads.

## Naming Conventions

| Term          | Meaning                                        |
|---------------|------------------------------------------------|
| `Symbol`      | Any named entity (class, method, field)        |
| `Reference`   | A usage site pointing to a Symbol              |
| `Declaration` | The definition site of a Symbol                |
| `Diagnostic`  | An emitted analysis finding                    |
| `IR`          | Normalized semantic representation             |
| `Frontend`    | Language-specific parser layer                 |
| `Fingerprint` | Content hash + metadata for change detection  |
| `Batch`       | A group of IR events sent to the writer thread |

Use these terms consistently. Do not invent synonyms.

## Module Boundary Rules

| Crate           | MUST NOT                                              |
|-----------------|-------------------------------------------------------|
| `frontend-java` | Access SQLite, perform semantic resolution, manage cache |
| `storage`       | Parse AST, evaluate rules, import `frontend-*`        |
| `search`        | Store relational metadata, write to SQLite            |
| `rules`         | Parse source files, write to SQLite directly          |
| `ir`            | Import any crate except `core`                        |
| `lsp`           | Perform parsing, write to storage                     |

## Repository Layout

```
workspace/
├── core/
├── ir/
├── frontend-common/
├── frontend-java/
├── storage/
├── search/
├── rules/
├── lsp/
├── cli/
└── tests/
    ├── fixtures/           # .java files for parser tests
    ├── integration/        # cross-crate integration tests
    └── benchmarks/         # cargo bench targets
queries/
└── java/
    ├── classes.scm
    ├── methods.scm
    ├── imports.scm
    └── complexity.scm
docs/
rules/                      # YAML/JSON rule definitions
```

## Comments Policy

Write no comments by default. Add a comment only when the **why** is non-obvious:
- A hidden constraint or external requirement
- A subtle invariant that would surprise a reader
- A workaround for a specific tree-sitter behavior or SQLite quirk

Do not comment what the code does — well-named identifiers already do that.
Do not reference issue numbers, PR names, or callers in comments.
