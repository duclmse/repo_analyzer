# Architecture Overview

## System Layers

```
┌─────────────────────────────────────────────────┐
│                     CLI                         │
│  scan | index | search | diagnostics | export   │
└────────────────────┬────────────────────────────┘
                     │
┌────────────────────▼────────────────────────────┐
│              Analysis Engines                   │
│    rules | metrics | semantic-lite resolution   │
└────────────────────┬────────────────────────────┘
                     │
┌────────────────────▼────────────────────────────┐
│           Normalized IR Layer                   │
│   ir crate: FileIR, ClassIR, MethodIR, etc.     │
└────────────────────┬────────────────────────────┘
                     │
        ┌────────────┴────────────┐
        │                         │
┌───────▼───────┐        ┌────────▼────────┐
│ frontend-java │        │ frontend-common │
│  tree-sitter  │        │ shared parsing  │
│  CST → IR     │        │   utilities     │
└───────────────┘        └─────────────────┘

┌─────────────────────────────────────────────────┐
│               Storage Layer                     │
│  SQLite (metadata) | Tantivy (search index)     │
└─────────────────────────────────────────────────┘
```

## Crate Responsibilities

| Crate             | Responsibility                                    | Must NOT                                   |
| ----------------- | ------------------------------------------------- | ------------------------------------------ |
| `frontend-java`   | Parse Java via tree-sitter, extract IR            | Access SQLite, perform semantic resolution |
| `frontend-common` | Shared parsing utilities, mmap, query compilation | Contain language-specific logic            |
| `ir`              | Define normalized IR structs and IDs              | Contain parsing or storage logic           |
| `storage`         | SQLite schema, persistence, incremental cache     | Parse AST, evaluate rules                  |
| `search`          | Tantivy indexes, fuzzy/prefix lookup              | Store relational metadata                  |
| `rules`           | Rule definitions, metric/AST/semantic checks      | Access storage directly, parse CST         |
| `lsp`             | LSP protocol, goto-def, find-refs, diagnostics    | Perform parsing, write to storage          |
| `cli`             | User-facing commands, orchestration               | Contain business logic                     |
| `core`            | Shared primitives: IDs, errors, config, logging   | Import from higher-level crates            |

## Data Flow

### Initial Index

```
Filesystem walk (ignore crate)
    ↓ file paths
Parallel parse workers (rayon)
    ↓ mmap → tree-sitter → IR
IR batch collector
    ↓ batched IR events
Single DB writer thread (rusqlite)
    ↓
SQLite + Tantivy
```

### Incremental Update

```
File change detected
    ↓
Fingerprint check (blake3)
    ↓ changed
Invalidate file symbols in DB
    ↓
Re-parse file → new IR
    ↓
Re-evaluate rules → diagnostics
    ↓
Update DB and search index
```

### Query Flow

```
User query (CLI / LSP)
    ↓
search crate (Tantivy) → symbol candidates
    ↓
storage crate (SQLite) → full metadata
    ↓
Response to caller
```

## Threading Model

- **Rayon thread pool**: all CPU-bound parsing and extraction
- **Single SQLite writer thread**: serializes all DB writes via channel
- **No async runtime**: IO is blocking; async avoided unless networking is
  introduced
- **Parser-per-thread**: each rayon worker owns its own `tree_sitter::Parser`

## Workspace Layout

```
workspace/
├── core/               # primitives, IDs, error types, config
├── ir/                 # IR structs and ID types
├── frontend-common/    # mmap, query compilation, shared parse utils
├── frontend-java/      # Java-specific tree-sitter frontend
├── storage/            # SQLite schema, persistence, incremental cache
├── search/             # Tantivy indexing and search
├── rules/              # rule engine, diagnostics
├── lsp/                # LSP server implementation
├── cli/                # CLI binary
└── tests/              # integration tests, fixtures, benchmarks
```
