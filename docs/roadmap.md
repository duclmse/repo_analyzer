# Roadmap

## Phase 1 — Parser Frontend and Metrics (V1 Foundation)

**Goal**: Scan a Java repository, extract method-level metrics, display results via CLI.

Deliverables:
- `frontend-java`: tree-sitter parse + IR extraction for classes, methods, imports
- `ir`: `FileIR`, `ClassIR`, `MethodIR`, `MethodMetrics`, ID types
- `core`: `FileFingerprint`, `SymbolId`, error types
- `cli scan`: walk repo, parse files in parallel, print metrics table
- Parser correctness tests against `tests/fixtures/`

Acceptance criteria:
- Parses 100K LOC in < 200ms
- Correctly extracts cyclomatic and cognitive complexity
- Handles tricky Java syntax: generics, lambdas, nested classes, annotations

---

## Phase 2 — SQLite Persistence and Incremental Indexing

**Goal**: Persist the index to disk; re-index only changed files.

Deliverables:
- `storage`: SQLite schema, writer thread, batch insert, cascade invalidation
- `FileFingerprint` comparison (fast path: mtime/size; slow path: BLAKE3)
- `cli index`: persist index to `.repo-analyzer/` directory
- `cli scan` uses existing index on re-run, reports delta

Acceptance criteria:
- Cold index of 1M LOC persists in < 1s
- Warm rescan with 1 changed file completes in < 50ms
- DB survives crash and restarts cleanly (WAL mode)

---

## Phase 3 — Semantic-Lite Resolution

**Goal**: Track cross-file relationships: inheritance, imports, method call sites.

Deliverables:
- `file_deps` table: import and inheritance dependencies
- Dependency-aware incremental invalidation (one-hop)
- Class hierarchy APIs in `storage`
- `cli graph`: show class relationships

Acceptance criteria:
- Correctly resolves superclass/interface names across files
- Invalidating a base class triggers dependent file re-evaluation

---

## Phase 4 — Symbol Search

**Goal**: Fast fuzzy symbol lookup and repository text search.

Deliverables:
- `search`: Tantivy schema, indexing pipeline, search APIs
- `cli search <query>`: fuzzy symbol search with ranked results
- Tantivy index kept in sync with DB on incremental updates

Acceptance criteria:
- Fuzzy symbol lookup latency < 5ms at 1M LOC
- Prefix autocomplete returns results < 2ms

---

## Phase 5 — Rule Engine and Diagnostics

**Goal**: Evaluate configurable rules; emit diagnostics and SARIF output.

Deliverables:
- `rules`: metric rules, AST pattern rules (tree-sitter query-backed), semantic-lite rules
- Rule definitions in `rules/` directory as YAML
- `cli check`: run rules, print diagnostics
- `cli export --format sarif`: emit SARIF 2.1

Acceptance criteria:
- Metric rule (complexity > 15) produces correct diagnostics
- AST pattern rule (empty catch) fires on known fixtures
- SARIF output validates against schema

---

## Phase 6 — LSP Backend

**Goal**: Provide IDE integration via Language Server Protocol.

Deliverables:
- `lsp`: LSP server binary, diagnostics push, goto-definition, find-references, workspace symbol search
- Uses existing incremental index; no re-parsing in LSP layer
- File-watch integration for real-time updates

Acceptance criteria:
- goto-definition resolves class/method declarations
- find-references returns all call sites
- Diagnostics pushed on file save within < 200ms

---

## Deferred (Post-V1)

- Kotlin frontend (`frontend-kotlin`)
- Scala frontend (`frontend-scala`)
- Taint analysis / interprocedural dataflow
- SSA / symbolic execution
- Distributed / cloud indexing
- AI-assisted analysis
- Advanced rename refactoring
- Semantic code completion
