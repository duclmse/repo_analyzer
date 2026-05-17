For a project of this complexity, the quality of AI-generated implementation depends less on the model and more on the engineering constraints and execution framework you provide.

Right now you have:

* strong architecture direction
* clear tech stack
* good boundaries

But to get consistently high-quality output from AI agents, you still need several critical pieces of “project infrastructure”.

Without these, agents tend to:

* overengineer
* drift architecture
* create inconsistent APIs
* produce incompatible modules
* ignore performance constraints
* invent abstractions
* duplicate logic

---

# Most Important Missing Pieces

---

# 1. Explicit Engineering Philosophy

This is extremely important.

AI agents need strong guidance on:

* abstraction tolerance
* optimization philosophy
* code style
* ownership model
* acceptable complexity

Otherwise implementations drift badly.

---

# Recommended Engineering Philosophy

You should define something like:

```text id="8x1o1s"
- performance-oriented but maintainable
- avoid premature generalization
- explicit ownership preferred
- prefer data-oriented design
- minimize allocations
- avoid unnecessary async
- avoid hidden magic
- prefer simple deterministic pipelines
- APIs should be stable and composable
- incremental-first design
- profile before optimizing
```

This dramatically improves implementation consistency.

---

# 2. Strict Crate Policy

Critical.

Otherwise AI agents will:

* pull huge dependency trees
* introduce slow abstractions
* use unstable crates
* duplicate functionality

---

# Define Approved Crates

Example:

```text id="a0pqsi"
ALLOWED:
- tree-sitter
- rayon
- memmap2
- rusqlite
- tantivy
- serde
- smallvec
- hashbrown
- parking_lot
- ignore
- blake3

DISCOURAGED:
- tokio
- diesel
- heavy ORM layers
- giant framework crates
```

Very important.

---

# 3. Error Handling Policy

AI agents frequently create terrible error systems.

Need explicit rules.

---

# Recommended Policy

```text id="d8pw3u"
- libraries use thiserror
- applications use anyhow
- avoid panic except unrecoverable corruption
- errors must preserve context
- avoid stringly-typed errors
```

---

# 4. Logging / Observability Standards

Very important for large indexing systems.

Otherwise debugging becomes impossible.

---

# Define:

```text id="tjlwm1"
- tracing crate
- structured logs
- timing spans
- indexing metrics
- benchmark hooks
```

---

# 5. Performance Budgets

This massively improves AI output quality.

Without explicit budgets, agents often write:

* allocation-heavy code
* O(n²) traversals
* full-tree scans

---

# Define Hard Targets

Example:

```text id="1u2o1n"
- no full CST retention
- avoid per-node heap allocations
- parsing must remain streaming-oriented
- repository indexing memory budget:
  < 2GB for 10M LOC
- symbol lookup latency:
  < 5ms
```

---

# 6. API Design Conventions

Critical for long-term maintainability.

---

# Example Standards

```text id="if1m9j"
- IDs instead of Strings
- immutable IR objects
- builder patterns avoided unless justified
- explicit lifetimes preferred
- no global mutable state
- APIs must be incremental-safe
```

---

# 7. Clear Boundary Definitions

This is HUGE.

You already defined modules, but you should define forbidden responsibilities too.

Example:

---

# frontend-java MUST NOT

```text id="j1iy5z"
- access SQLite
- perform semantic resolution
- manage incremental cache
```

---

# storage MUST NOT

```text id="9stn0n"
- parse AST
- perform rule evaluation
```

These constraints prevent architectural collapse.

---

# 8. IR Stability Rules

Critical.

Otherwise agents continuously mutate IR structures.

---

# Define:

```text id="mz6i57"
- IR is canonical internal representation
- CST must never leak across layers
- IR changes require migration planning
- IR should be append-friendly
```

---

# 9. Naming Conventions

Massively underrated.

AI agents otherwise produce:

* inconsistent terminology
* duplicated concepts

---

# Define Canonical Vocabulary

Example:

| Term        | Meaning                            |
| ----------- | ---------------------------------- |
| Symbol      | named entity                       |
| Reference   | usage site                         |
| Declaration | definition site                    |
| Diagnostic  | emitted issue                      |
| IR          | normalized semantic representation |
| Frontend    | language parser layer              |

This prevents semantic drift.

---

# 10. Repository Layout Standards

AI agents become MUCH better when directory structure is fixed.

---

# Define:

```text id="0uzn5t"
src/
tests/
benchmarks/
fixtures/
schemas/
queries/
rules/
```

---

# 11. Benchmark Corpus

Critical.

Otherwise optimization becomes fictional.

You should prepare:

* tiny repo
* medium repo
* huge repo

Preferably:

* real open-source Java projects

---

# Recommended Benchmark Repositories

Good candidates:

* [Spring Framework](https://github.com/spring-projects/spring-framework?utm_source=chatgpt.com)
* [Elasticsearch](https://github.com/elastic/elasticsearch?utm_source=chatgpt.com)
* [Apache Kafka](https://github.com/apache/kafka?utm_source=chatgpt.com)

These expose scaling issues early.

---

# 12. Golden Test Fixtures

Extremely important.

Prepare:

* tricky Java syntax
* generics
* annotations
* nested classes
* lambdas
* malformed code

This stabilizes parser behavior.

---

# 13. Explicit Scalability Constraints

Need to define:

```text id="ksnsqe"
supported:
- 1M files?
- 50M LOC?
- SSD-only?
- memory limits?
```

Otherwise architecture assumptions become inconsistent.

---

# 14. Incremental Semantics Rules

One of the hardest parts.

Need explicit invalidation philosophy.

Example:

```text id="3t8zvb"
- changed file invalidates local symbols
- imports invalidate dependent files
- inheritance changes invalidate subclasses
```

Without this, agents invent incompatible invalidation logic.

---

# 15. Concurrency Rules

Very important.

AI agents often misuse async.

---

# Strong Recommendation

Define:

```text id="g0o4dw"
- CPU-bound → rayon
- IO-bound → blocking acceptable
- avoid async unless networking exists
- SQLite accessed through dedicated writer
```

---

# 16. Query Strategy Rules

Need explicit policy.

Example:

```text id="nzyvpa"
- Tree-sitter queries preferred
- recursive traversal discouraged
- queries compiled once globally
```

Very important for performance consistency.

---

# 17. Rule Engine Scope Boundaries

Prevent future chaos.

Define explicitly:

---

# Supported Initially

```text id="fx6c0q"
- metric rules
- AST pattern rules
- semantic-lite rules
```

---

# Unsupported

```text id="kz5t1m"
- taint analysis
- SSA
- symbolic execution
- interprocedural dataflow
```

---

# 18. Migration Strategy

Very important for persistent indexes.

Need explicit policy for:

* schema migrations
* index rebuilds
* compatibility

---

# 19. Security / Trust Model

If scanning arbitrary repositories:

* avoid executing build files
* avoid annotation processors
* avoid arbitrary plugin execution

Need explicit sandbox assumptions.

---

# 20. AI Agent Workflow Itself

This is actually one of the most important missing pieces.

You should define how agents work.

---

# Recommended Workflow

## Architecture Agent

Responsible for:

* interfaces
* boundaries
* schema

---

## Implementation Agent

Responsible for:

* concrete modules
* tests
* benchmarks

---

## Review Agent

Responsible for:

* performance
* allocations
* API consistency
* ownership correctness

---

## Benchmark Agent

Responsible for:

* profiling
* regression tests
* scalability validation

This multi-agent separation dramatically improves quality.

---

# MOST IMPORTANT THING YOU STILL NEED

You still need:

# A Concrete V1 Specification

Not architecture.

Actual product behavior.

Example:

```text id="ig6e18"
V1 must:
- scan repositories
- persist symbol index
- detect complexity violations
- support fuzzy symbol search
- export SARIF
- support incremental rescans
```

with:

* exact CLI behavior
* expected outputs
* example repositories
* performance targets
* acceptance tests

Without this, AI agents optimize for architecture instead of shipping functionality.

---

# Strong Recommendation

Before implementation, create:

```text id="gmm7z6"
docs/
 ├── architecture.md
 ├── ir.md
 ├── storage.md
 ├── query-engine.md
 ├── incremental-indexing.md
 ├── performance-budget.md
 ├── coding-standards.md
 ├── roadmap.md
 └── v1-spec.md
```

This gives AI agents stable reference material and dramatically improves consistency.

---

# Final Advice

The biggest risk for this project is NOT performance.

Rust + Tree-sitter can handle the scale.

The biggest risks are:

```text id="97yn46"
- architectural drift
- semantic scope explosion
- unstable IR
- overengineering
- accidental compiler construction
```

Your preparation should primarily constrain those risks.
