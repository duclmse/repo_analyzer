# CLAUDE.md

This file configures Claude Code's behavior for this repository.

## Project

High-performance Java static analysis engine in Rust.
See [AGENTS.md](AGENTS.md) for full engineering constraints — those apply to you too.
See [docs/phases/](docs/phases/) for the current implementation spec.

## Build & Test Commands

```bash
# Build everything
cargo build --workspace

# Run all tests
cargo test --workspace

# Run a specific crate's tests
cargo test -p frontend-java

# Run a specific test by name
cargo test -p frontend-java test_complexity_known

# Run benchmarks
cargo bench --workspace

# Check without building
cargo check --workspace

# Clippy (treat warnings as errors)
cargo clippy --workspace -- -D warnings

# Format
cargo fmt --all
```

## Before Marking Any Task Done

- `cargo check --workspace` passes
- `cargo test --workspace` passes
- `cargo clippy --workspace -- -D warnings` passes
- No `String` fields introduced in `ir` crate structs
- No tree-sitter `Tree` retained after extraction
- No `unwrap()` added in library crates

## Working Style

- Implement exactly what the current phase doc specifies. Do not add features beyond it.
- When a design decision isn't specified, default to the approach in [AGENTS.md](AGENTS.md).
- When editing an existing file, read it fully before making changes.
- Prefer editing existing files to creating new ones.
- After implementing a section of a phase, update the acceptance criteria checkboxes in the phase document.

## Codebase Navigation

| What you're looking for       | Where to look                            |
|-------------------------------|------------------------------------------|
| IR struct definitions         | `ir/src/`                                |
| Java extraction logic         | `frontend-java/src/`                     |
| Tree-sitter query files       | `queries/java/*.scm`                     |
| SQLite schema                 | `storage/src/schema.rs`                  |
| Writer thread                 | `storage/src/writer.rs`                  |
| CLI subcommands               | `cli/src/commands/`                      |
| Test fixtures                 | `tests/fixtures/java/`                   |
| Integration tests             | `tests/integration/`                     |
| Benchmarks                    | `tests/benchmarks/`                      |
| Phase specs                   | `docs/phases/phase-N-*.md`               |

## Key Architectural Invariants

These are the constraints most likely to be violated accidentally:

1. **No String in IR.** `MethodIR`, `ClassIR`, `FileIR` use `SymbolId` — never raw `String`.
2. **CST stays in frontend-java.** tree-sitter types never appear outside `frontend-java` or `frontend-common`.
3. **One DB writer.** Only the writer thread in `storage` touches the `rusqlite::Connection`. Rayon workers send batches via channel.
4. **No async.** No `tokio`, no `async fn` outside of `lsp` (if `lsp-server` requires it). Use `rayon` for parallelism.
5. **Queries compiled once.** `QueryRegistry::load()` at startup. Never construct a `tree_sitter::Query` inside a per-file loop.

## Notes on Implementation Decisions

Implementation notes discovered during coding go into the relevant phase document under an `## Implementation Notes` section at the bottom. This keeps the phase docs accurate for future agents.

Example of what to record:
- A tree-sitter grammar quirk that required a workaround
- A SQLite behavior that differed from documentation
- A performance issue discovered and how it was resolved
- An API shape that had to change from what the spec described

Do not record things derivable from reading the code (function names, file structure).
Record only the *why* — things that would surprise a future implementer.
