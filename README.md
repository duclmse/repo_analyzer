# repo-analyzer

A high-performance static analysis and code intelligence engine for JVM repositories, written in Rust.

## Goals

- Repository-scale indexing (10M–50M LOC on developer hardware)
- Semantic-lite analysis: classes, methods, inheritance, call sites
- Incremental indexing — only reparse changed files
- Configurable rule engine with SARIF export
- Fast fuzzy symbol search
- LSP server for IDE integration

## Non-goals

- Full compiler equivalence or type inference
- Taint analysis / symbolic execution / dataflow
- Distributed or cloud infrastructure
- AI-assisted analysis

## Status

| Phase | Description                          | Status      |
|-------|--------------------------------------|-------------|
| 1     | Parser frontend + metrics            | In progress |
| 2     | SQLite persistence + incremental     | Planned     |
| 3     | Semantic-lite resolution             | Planned     |
| 4     | Symbol search (Tantivy)              | Planned     |
| 5     | Rule engine + SARIF diagnostics      | Planned     |
| 6     | LSP backend                          | Planned     |

## Quick Start

```bash
# Scan a repository (no persistence)
cargo run --bin repo-analyzer -- scan /path/to/java/repo

# Build all crates
cargo build --workspace

# Run all tests
cargo test --workspace

# Run benchmarks
cargo bench --workspace
```

## Workspace Layout

```
workspace/
├── core/               # Shared primitives: IDs, error types, fingerprint
├── ir/                 # Normalized IR structs (FileIR, ClassIR, MethodIR)
├── frontend-common/    # mmap reader, tree-sitter query registry
├── frontend-java/      # Java parser: CST → IR extraction
├── storage/            # SQLite schema, writer thread, persistence
├── search/             # Tantivy symbol search index
├── rules/              # Rule engine, diagnostics, SARIF export
├── lsp/                # LSP server (goto-def, find-refs, diagnostics)
├── cli/                # CLI binary: scan, index, check, search, export, lsp
└── tests/              # Integration tests, fixtures, benchmarks
queries/
└── java/               # Tree-sitter .scm query files
docs/
└── phases/             # Per-phase implementation specs
rules/                  # YAML rule definitions
```

## CLI Commands

```bash
# Scan and print metrics (no DB required)
repo-analyzer scan <repo-path> [--threshold 15] [--top 20]

# Build or update the persistent index
repo-analyzer index <repo-path> [--db <path>]

# Evaluate rules, print diagnostics
repo-analyzer check <repo-path> [--rules rules/] [--severity error]

# Fuzzy symbol search
repo-analyzer search <query> [--kind class|method] [--limit 20]

# Export diagnostics as SARIF 2.1
repo-analyzer export --format sarif [--output results.sarif]

# Show class inheritance graph
repo-analyzer graph <class-name> [--depth 3]

# Launch LSP server (stdin/stdout wire protocol)
repo-analyzer lsp [--log-file /tmp/repo-analyzer.log]
```

## Performance Targets

| Repository Size | Cold Index | Symbol Lookup |
|-----------------|------------|---------------|
| 100K LOC        | < 200ms    | < 1ms         |
| 1M LOC          | < 1s       | < 5ms         |
| 10M LOC         | < 10s      | < 5ms         |

## Documentation

- [Architecture](docs/architecture.md)
- [IR Design](docs/ir.md)
- [Storage](docs/storage.md)
- [Query Engine](docs/query-engine.md)
- [Incremental Indexing](docs/incremental-indexing.md)
- [Performance Budget](docs/performance-budget.md)
- [Coding Standards](docs/coding-standards.md)
- [Roadmap](docs/roadmap.md)
- [V1 Specification](docs/v1-spec.md)

## Technology Stack

| Concern        | Crate                  |
|----------------|------------------------|
| Parsing        | tree-sitter + tree-sitter-java |
| Parallelism    | rayon                  |
| Filesystem     | ignore                 |
| Memory mapping | memmap2                |
| Storage        | rusqlite (SQLite WAL)  |
| Search         | tantivy                |
| Hashing        | blake3                 |
| Serialization  | serde + rmp-serde      |
| Interning      | string-interner        |
| Logging        | tracing                |
