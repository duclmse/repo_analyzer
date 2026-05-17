# Master System Prompt / Architecture Specification for AI Agents

Use this as the primary implementation specification for AI coding agents.

---

# Project Overview

Build a production-grade high-performance static analysis and code intelligence engine for JVM repositories.

Primary language:

* Rust

Primary parsing technology:

* [tree-sitter-java](https://github.com/tree-sitter/tree-sitter-java?utm_source=chatgpt.com)

Primary goals:

* repository-scale indexing
* semantic-lite analysis
* incremental indexing
* high-performance search
* static analysis rule engine
* LSP-grade symbol intelligence
* CI/SARIF integration

Non-goals:

* AI/embedding systems
* full compiler equivalence
* bytecode execution
* symbolic execution
* distributed/cloud infrastructure
* full CodeQL-style dataflow

The architecture must prioritize:

* low latency
* incremental updates
* memory efficiency
* maintainability
* multi-language extensibility
* repository-scale performance

Target repository scale:

* 10M–50M LOC on developer hardware.

---

# Core Architectural Principles

## 1. Incremental-First Design

The system must fundamentally support:

* incremental indexing
* partial invalidation
* selective reparsing
* persistent repository state

Avoid architectures optimized only for batch scanning.

---

# 2. Frontend/IR Separation

Tree-sitter CST must NEVER become the system-wide representation.

Architecture:

```text id="z3w2gc"
frontend parser
    ↓
normalized IR
    ↓
analysis engines
    ↓
storage/search/reporting
```

All analyzers must operate on IR, not raw Tree-sitter nodes.

---

# 3. Language-Agnostic Core

Even though V1 is Java-only:

* avoid Java-specific assumptions in core layers
* separate language frontends from analysis engine

Expected future support:

* Kotlin
* Scala

---

# 4. Allocation Minimization

Performance requirements are repository-scale.

Avoid:

* unnecessary String allocations
* recursive AST materialization
* cloning large structures

Prefer:

* byte slices
* interned symbols
* arenas
* compact IDs
* streaming extraction

---

# 5. Query-Driven Extraction

Do NOT recursively traverse entire CSTs unnecessarily.

Use:

* Tree-sitter queries
* targeted captures
* streaming extraction

Compile queries once globally.

---

# 6. Canonical Metadata Storage

Use SQLite as canonical persistent metadata storage.

SQLite stores:

* symbols
* metrics
* diagnostics
* references
* relationships

Do NOT use Tantivy as primary database.

---

# 7. Search Engine Separation

Tantivy is used ONLY for:

* symbol search
* fuzzy lookup
* repository code search

NOT relational metadata.

---

# 8. Single DB Writer Model

Avoid concurrent SQLite writers.

Architecture:

```text id="dlk0mi"
workers
    ↓
batched events
    ↓
single DB writer thread
```

---

# Technology Stack

## Parsing

* [tree-sitter](https://crates.io/crates/tree-sitter?utm_source=chatgpt.com)
* [tree-sitter-java](https://crates.io/crates/tree-sitter-java?utm_source=chatgpt.com)

---

# Parallelism

* [rayon](https://crates.io/crates/rayon?utm_source=chatgpt.com)

Use work-stealing parallelism.

---

# Filesystem Walking

* [ignore crate](https://crates.io/crates/ignore?utm_source=chatgpt.com)

Must support:

* .gitignore
* hidden files
* exclusions
* parallel traversal

---

# Memory Mapping

* [memmap2](https://crates.io/crates/memmap2?utm_source=chatgpt.com)

All parsing should operate on mmap-backed byte slices.

---

# Storage

* [rusqlite](https://crates.io/crates/rusqlite?utm_source=chatgpt.com)

SQLite is canonical metadata database.

Use:

* WAL mode
* prepared statements
* batched inserts

---

# Search

* [tantivy](https://github.com/quickwit-oss/tantivy?utm_source=chatgpt.com)

Search-only responsibilities.

---

# Hashing

* [blake3](https://crates.io/crates/blake3?utm_source=chatgpt.com)

Used for:

* incremental invalidation
* file fingerprints

---

# Serialization

* serde
* rmp-serde

Prefer MessagePack internally.

Avoid JSON internally.

---

# String Interning

Use:

* string-interner crate

All:

* package names
* class names
* method names
* paths

must be interned.

---

# Workspace Layout

```text id="j9e6xz"
workspace/
├── core/
├── ir/
├── storage/
├── search/
├── rules/
├── lsp/
├── cli/
├── frontend-java/
├── frontend-common/
└── tests/
```

---

# Core Modules

# frontend-java

Responsibilities:

* Tree-sitter parsing
* CST queries
* extraction into IR
* syntax diagnostics

Must NOT:

* perform semantic analysis
* directly write database rows

---

# ir

Defines normalized semantic-lite IR.

Example structures:

```rust id="1i78c6"
pub struct Method {
    pub id: MethodId,
    pub class: ClassId,
    pub name: SymbolId,
    pub return_type: TypeId,
    pub parameters: SmallVec<[TypeId; 4]>,
    pub metrics: MethodMetrics,
}
```

IR must:

* be compact
* avoid Strings
* use IDs extensively

---

# storage

Responsibilities:

* SQLite schema
* migrations
* persistence
* incremental invalidation
* symbol tables
* relationship storage

Must expose:

* repository graph APIs
* symbol lookup APIs
* incremental update APIs

---

# search

Responsibilities:

* Tantivy indexes
* symbol search
* fuzzy lookup
* repository text search

Must remain separate from relational metadata.

---

# rules

Responsibilities:

* AST pattern rules
* metric rules
* semantic-lite rules
* diagnostics generation

Must support:

* JSON/YAML rule definitions
* Tree-sitter query-based rules

Do NOT implement dataflow initially.

---

# lsp

Responsibilities:

* goto definition
* find references
* diagnostics
* symbol search
* rename support

Must use incremental repository index.

---

# cli

Responsibilities:

* scan
* index
* search
* diagnostics
* export
* benchmark

---

# Incremental Indexing Design

The system must persist repository state.

---

# File Fingerprint

```rust id="qol7vl"
pub struct FileFingerprint {
    pub size: u64,
    pub modified: u64,
    pub hash: [u8; 32],
}
```

Hash:

* BLAKE3

---

# Incremental Pipeline

```text id="6rq0yo"
file changed
    ↓
invalidate symbols
    ↓
reparse file
    ↓
rebuild local graph
    ↓
update references
    ↓
emit diagnostics
```

---

# Dependency Graph

Track:

```text id="w2j7xw"
file → imports
symbol → references
class → inheritance
method → invocations
```

Required for selective invalidation.

---

# Parsing Design

# Parser Ownership

Each worker thread owns its own parser instance.

Never share parser across threads.

---

# Parsing Pipeline

```text id="c7g13q"
mmap file
    ↓
tree-sitter parse
    ↓
query captures
    ↓
IR extraction
    ↓
metrics extraction
```

---

# Query Usage

Use Tree-sitter queries heavily.

Avoid:

* full recursive traversal
* full CST materialization

---

# Example Query

```scheme id="6xj1p4"
(method_declaration
  name: (identifier) @method.name
  body: (block) @method.body)
```

Queries must be:

* compiled once
* cached globally

---

# Metrics Engine

Support:

## Method Metrics

* line count
* cyclomatic complexity
* cognitive complexity
* nesting depth
* parameter count

---

# Complexity Detection

Use query captures for:

```text id="m2l42d"
if_statement
for_statement
while_statement
catch_clause
switch_label
conditional_expression
```

Avoid recursive walkers where possible.

---

# Semantic-Lite Model

The system supports:

| Feature              | Support       |
| -------------------- | ------------- |
| packages             | yes           |
| imports              | yes           |
| inheritance          | yes           |
| interfaces           | yes           |
| annotations          | metadata only |
| method references    | approximate   |
| overload resolution  | partial       |
| generics             | shallow       |
| compiler equivalence | no            |

---

# SQLite Schema Guidelines

Use normalized tables.

---

# Required Tables

## files

```sql id="1j8uvx"
CREATE TABLE files (
    id INTEGER PRIMARY KEY,
    path TEXT UNIQUE,
    hash BLOB,
    modified INTEGER
);
```

---

# classes

```sql id="vzx43f"
CREATE TABLE classes (
    id INTEGER PRIMARY KEY,
    file_id INTEGER,
    package_name TEXT,
    class_name TEXT
);
```

---

# methods

```sql id="m6d4du"
CREATE TABLE methods (
    id INTEGER PRIMARY KEY,
    class_id INTEGER,
    method_name TEXT,
    start_line INTEGER,
    end_line INTEGER,
    complexity INTEGER,
    cognitive_complexity INTEGER
);
```

---

# references

```sql id="vhawgr"
CREATE TABLE references (
    id INTEGER PRIMARY KEY,
    source_method INTEGER,
    target_symbol TEXT
);
```

---

# SQLite Performance Requirements

Enable:

```sql id="ktkmj9"
PRAGMA journal_mode=WAL;
PRAGMA synchronous=NORMAL;
PRAGMA temp_store=MEMORY;
PRAGMA mmap_size=30000000000;
```

Use:

* prepared statements
* transactions
* batch inserts

---

# Tantivy Design

Tantivy indexes:

* symbol names
* code snippets
* comments
* searchable text

NOT relational metadata.

---

# Search Capabilities

Support:

* fuzzy symbol search
* method lookup
* repository grep
* prefix search

---

# Rule Engine Design

Start simple.

---

# Rule Types

## Metric Rules

Example:

```yaml id="ok3lxb"
type: metric
metric: cyclomatic_complexity
operator: ">"
value: 15
```

---

# AST Pattern Rules

Backed by Tree-sitter queries.

Example:

```scheme id="v7t7u5"
(catch_clause
  body: (block) @empty.catch)
```

---

# Semantic Rules

Example:

* forbidden imports
* layer violations
* controller → repository direct access

---

# Diagnostics Model

```rust id="3h6fmx"
pub struct Diagnostic {
    pub severity: Severity,
    pub file: FileId,
    pub range: TextRange,
    pub message: SymbolId,
}
```

---

# LSP Scope

Initial support:

* diagnostics
* goto definition
* find references
* workspace symbol search

Avoid:

* advanced refactoring
* semantic completion

initially.

---

# Performance Requirements

Target performance:

| Repository Size | Target |
| --------------- | ------ |
| 100K LOC        | <200ms |
| 1M LOC          | <1s    |
| 10M LOC         | <10s   |

on modern SSD-equipped developer machines.

---

# Performance Constraints

The implementation MUST:

* minimize allocations
* avoid decoding UTF-8 unnecessarily
* avoid storing raw CSTs
* avoid recursive allocation-heavy traversals

---

# Recommended Memory Strategy

Prefer:

* arenas
* interned symbols
* compact integer IDs
* SmallVec
* byte slices

Avoid:

* deeply nested owned Strings
* cloning Trees
* storing full CSTs

---

# Testing Requirements

Must include:

* parser correctness tests
* repository-scale benchmarks
* incremental invalidation tests
* SQLite persistence tests
* concurrency stress tests

---

# Benchmark Requirements

Include:

* cold indexing benchmark
* warm incremental benchmark
* memory usage benchmark
* query latency benchmark

---

# Non-Goals

The implementation MUST NOT initially attempt:

* SSA
* symbolic execution
* taint analysis
* compiler equivalence
* distributed indexing
* cloud architecture
* AI-assisted analysis

---

# Development Roadmap

# Phase 1

Implement:

* parser frontend
* method extraction
* metrics
* CLI scan

---

# Phase 2

Implement:

* SQLite persistence
* incremental indexing
* symbol graph

---

# Phase 3

Implement:

* semantic-lite resolution
* reference tracking
* inheritance graph

---

# Phase 4

Implement:

* Tantivy search
* fuzzy symbol search
* repository grep

---

# Phase 5

Implement:

* rule engine
* diagnostics
* SARIF export

---

# Phase 6

Implement:

* LSP backend
* workspace symbol APIs
* goto definition

---

# Coding Standards

* Prefer explicit ownership semantics.
* Avoid premature abstraction.
* Avoid unnecessary async.
* Prefer deterministic performance.
* Use profiling before optimization.
* Design APIs around IDs, not Strings.
* Use zero-copy approaches where possible.

---

# Final Engineering Objective

Produce a maintainable, repository-scale static analysis platform with:

* incremental indexing
* semantic-lite JVM understanding
* high-performance repository search
* extensible rule engine
* IDE-grade symbol intelligence
* efficient persistent storage
* multi-language future extensibility

while maintaining:

* low operational complexity
* low memory overhead
* high throughput
* deterministic behavior.
