# Agent Instructions

This file is the primary reference for AI coding agents working on this repository.
Read it fully before writing any code. It prevents the most common failure modes.

---

## What This Project Is

A high-performance static analysis engine for Java repositories written in Rust.
It parses Java source via tree-sitter, extracts a normalized IR, persists it to SQLite,
and provides symbol search, rule evaluation, and LSP integration.

The full architecture is in [docs/architecture.md](docs/architecture.md).
The current phase spec is in [docs/phases/](docs/phases/).

---

## Engineering Philosophy

Follow these principles exactly. Deviating from them is the primary source of drift.

- **Performance-oriented but maintainable.** Don't sacrifice readability for micro-optimizations that haven't been profiled.
- **Avoid premature generalization.** Three similar concrete implementations beat one over-abstracted one.
- **Explicit ownership.** Prefer owned types and explicit lifetimes over `Arc<Mutex<>>` everywhere.
- **No unnecessary async.** This project has no async runtime. CPU-bound work uses `rayon`. Blocking IO is fine.
- **No hidden magic.** No macro-generated behavior that obscures data flow. No clever trait impls that change behavior invisibly.
- **Simple deterministic pipelines.** Data flows in one direction: parse → IR → storage. Don't invert this.
- **Incremental-first.** Every design decision must preserve the ability to re-index only changed files.
- **Profile before optimizing.** Do not micro-optimize without flame graph evidence.

---

## Crate Policy

### Approved — use these, do not substitute

| Crate              | Purpose                              |
|--------------------|--------------------------------------|
| `tree-sitter`      | Parsing                              |
| `tree-sitter-java` | Java grammar                         |
| `rayon`            | CPU-bound parallelism                |
| `memmap2`          | Memory-mapped file reads             |
| `rusqlite`         | SQLite storage                       |
| `tantivy`          | Full-text / fuzzy symbol search      |
| `serde`            | Serialization                        |
| `rmp-serde`        | MessagePack (prefer over JSON internally) |
| `smallvec`         | Stack-allocated small vectors        |
| `hashbrown`        | Fast hash maps                       |
| `parking_lot`      | Efficient mutexes                    |
| `ignore`           | Filesystem walking with .gitignore   |
| `blake3`           | File content hashing                 |
| `string-interner`  | Symbol interning                     |
| `thiserror`        | Error types in library crates        |
| `anyhow`           | Error handling in `cli`              |
| `crossbeam-channel`| Writer thread communication          |
| `tracing`          | Structured logging and spans         |

### Banned — do not add

| Crate      | Reason                                           |
|------------|--------------------------------------------------|
| `tokio`    | No async runtime in this project                 |
| `diesel`   | Heavy ORM; use `rusqlite` directly               |
| `sqlx`     | Async-first                                      |
| `reqwest`  | No HTTP in this project                          |

Before adding any crate not on either list: stop and ask. Do not proceed unilaterally.

---

## IR Rules — Most Important

The IR is the central contract of this system. Violating these rules breaks everything downstream.

1. **No `String` fields in IR structs.** Use `SymbolId` (interned) everywhere. `MethodIR`, `ClassIR`, `FileIR` must contain only IDs and numeric types.
2. **CST never crosses the frontend boundary.** `tree_sitter::Tree`, `tree_sitter::Node`, and raw byte offsets tied to a specific parse are internal to `frontend-java`. They must never appear in `ir`, `storage`, or any other crate.
3. **Drop the tree-sitter `Tree` before returning from `extract_file`.** Parse → extract → drop. Never store a `Tree`.
4. **IR structs are immutable after construction.** No mutable setters. Build once, then read-only.
5. **IR structs must be `serde`-serializable.** All fields must support `Serialize + Deserialize`.
6. **Adding optional fields is safe. Removing or reordering fields is not** — it requires a storage migration.

---

## Module Boundary Rules

These are hard constraints. Breaking them collapses the architecture.

| Crate           | MUST NOT                                                  |
|-----------------|-----------------------------------------------------------|
| `frontend-java` | Access SQLite, perform semantic resolution, manage cache  |
| `storage`       | Parse source files, import `frontend-java`, evaluate rules |
| `search`        | Store relational metadata, write to SQLite                |
| `rules`         | Parse source files, write to SQLite directly              |
| `ir`            | Import any crate except `core`                            |
| `lsp`           | Perform parsing, write to storage                         |
| `core`          | Import from any crate in this workspace                   |

If implementing a feature requires a crate to cross these lines, the design is wrong.
Reconsider the approach before writing code.

---

## Error Handling Rules

- Library crates (`ir`, `storage`, `search`, `rules`, `frontend-java`, `frontend-common`): use `thiserror`. Define a typed `Error` enum.
- Application crate (`cli`): use `anyhow`. Propagate with `.context("...")`.
- **No `unwrap()` in library code.** Use `?` or explicit `match`.
- **No `panic!` except truly unrecoverable state** (e.g. corrupted DB that cannot be opened at all).
- `expect("invariant: ...")` is acceptable only for conditions that cannot fail if the code is correct (e.g. a compiled query index).
- Errors must preserve context. Use `.context()` / `#[error("... {0}")]` chains. Never swallow errors silently.

---

## Concurrency Rules

| Workload              | Correct mechanism                      |
|-----------------------|----------------------------------------|
| CPU-bound file parsing | `rayon::par_iter` / `rayon::scope`    |
| SQLite writes         | Single dedicated writer thread only    |
| Shared read-only data | `Arc<T>` (no lock needed)             |
| Shared mutable data   | `Arc<parking_lot::RwLock<T>>`         |
| Async                 | **Do not use.** No async runtime.      |

`tree_sitter::Parser` is not `Send`. Use `thread_local!` — one parser per rayon worker thread, reused across files on that thread.

**Never share a `rusqlite::Connection` across threads.** The SQLite connection is owned exclusively by the writer thread.

---

## Performance Rules

These are hard constraints, not guidelines.

1. **Do not retain tree-sitter `Tree` objects after extraction.** Parse, extract, drop.
2. **Do not collect all CST nodes into a `Vec`.** Use `QueryCursor::matches()` streaming.
3. **Do not allocate a `String` per tree-sitter capture.** Intern via `Interner`, store `SymbolId`.
4. **Do not perform SQLite reads in rayon worker threads.** Workers are pure producers. Only the writer thread touches the DB connection.
5. **Do not compute BLAKE3 on every file.** Only compute the hash when `mtime` or `size` has changed.
6. **Batch DB inserts in transactions.** Never insert rows one-by-one in a loop without a surrounding transaction.

---

## Naming Conventions

Use these terms exactly. Do not invent synonyms.

| Term          | Meaning                                        |
|---------------|------------------------------------------------|
| `Symbol`      | Any named entity (class, method, field)        |
| `Reference`   | A usage site pointing to a Symbol              |
| `Declaration` | The definition site of a Symbol                |
| `Diagnostic`  | An emitted analysis finding                    |
| `IR`          | Normalized semantic representation             |
| `Frontend`    | Language-specific parser layer                 |
| `Fingerprint` | Content hash + metadata for change detection   |
| `Batch`       | A group of IR events sent to the writer thread |

---

## Tree-sitter Query Rules

- All queries live as `.scm` files in `crate/queries/java/`.
- All queries are compiled **once at startup** in `frontend-common::QueryRegistry::load()`.
- Never call `tree_sitter::Query::new(...)` inside a hot parsing loop.
- Use targeted queries. Do not walk the full CST recursively unless unavoidable.
- Never call `node.to_sexp()` in production code.

---

## Logging Rules

- Use `tracing` throughout. Never `println!` or `eprintln!` in library crates.
- `ERROR`: unrecoverable failures
- `WARN`: recoverable issues (skipped file, parse error on malformed source)
- `INFO`: per-batch progress, completion summaries
- `DEBUG`: per-file events
- `TRACE`: query execution details
- In the `lsp` crate: **never write to stdout** — it is the LSP wire transport. All logging goes to stderr or a file.

---

## Comment Policy

Write **no comments by default.**

Add a comment only when the *why* is non-obvious:
- A hidden external constraint
- A subtle invariant a reader would not expect
- A workaround for a specific tree-sitter or SQLite quirk

Do not explain what the code does. Do not reference issue numbers, PR names, task IDs, or callers.

---

## What to Implement Next

Check [docs/phases/](docs/phases/) for the current phase document.
Each phase file contains:
- Exact crates to introduce or modify
- Task breakdown with Rust API signatures
- Test fixtures to create
- Acceptance criteria (checkboxes)

Complete the acceptance criteria before marking a phase done.

---

## What Not to Build

Do not build any of the following, even if they seem helpful:

- Taint analysis or interprocedural dataflow
- SSA or symbolic execution
- A custom allocator
- An async runtime or executor
- A plugin system
- A config file format beyond YAML rule definitions
- An HTTP API or web UI
- Kotlin or Scala frontends (deferred)

If a feature is not in the current phase document, do not implement it.
