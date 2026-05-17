# Performance Budget

## Indexing Throughput Targets

| Repository Size | Cold Index | Warm Incremental (1 file changed) |
|-----------------|------------|-----------------------------------|
| 100K LOC        | < 200ms    | < 20ms                            |
| 1M LOC          | < 1s       | < 50ms                            |
| 10M LOC         | < 10s      | < 100ms                           |
| 50M LOC         | < 60s      | < 200ms                           |

Measured on: modern SSD-equipped developer machine (NVMe preferred), 8+ core CPU.

## Memory Budget

| Repository Size | Max RSS During Indexing |
|-----------------|-------------------------|
| 1M LOC          | < 200MB                 |
| 10M LOC         | < 800MB                 |
| 50M LOC         | < 2GB                   |

CSTs must not be retained after IR extraction. Parse, extract, discard.

## Query Latency Targets

| Operation                   | Target  |
|-----------------------------|---------|
| Symbol lookup (exact)       | < 1ms   |
| Symbol lookup (fuzzy)       | < 5ms   |
| Diagnostics for file        | < 2ms   |
| High-complexity method list | < 10ms  |
| Full-text grep (1M LOC)     | < 100ms |

## Hard Constraints

These are architectural invariants, not aspirations:

1. **No full CST retention.** After `IR::extract(tree)`, the tree-sitter tree is dropped.
2. **No per-node heap allocation during traversal.** Captures are iterated; IR structs are allocated once per method/class.
3. **No unnecessary UTF-8 decoding.** Tree-sitter operates on raw bytes. Identifiers are extracted as byte slices and interned without intermediate `String` allocation.
4. **No recursive materialization of AST into `Vec<Node>`.** Use `QueryCursor` streaming.
5. **No unbounded in-memory IR accumulation.** Batches are bounded; the writer thread drains them.
6. **No SQLite reads during parsing.** Parsing workers are pure producers; all DB I/O is in the writer thread.

## Allocation Guidelines

| Pattern              | Verdict | Alternative                          |
|----------------------|---------|--------------------------------------|
| `String` in IR       | Banned  | `SymbolId` (interned)                |
| `Vec<Node>` walk     | Banned  | `QueryCursor::matches` streaming     |
| Clone of `Tree`      | Banned  | Drop tree after extraction           |
| `Arc<String>`        | Avoid   | `SymbolId`                           |
| `SmallVec<[T; 4]>`   | Good    | Use for method params, interfaces    |
| Arena allocation     | Good    | Use for batch IR construction        |
| `Box<dyn Trait>`     | Avoid   | Prefer enum dispatch in hot paths    |

## Benchmark Corpus

Define three standard benchmarks using real open-source repositories:

| Tier   | Repository       | Approx LOC | Purpose                     |
|--------|------------------|------------|-----------------------------|
| Small  | Guava (subset)   | ~100K      | Parser correctness, latency |
| Medium | Spring Framework | ~1M        | Throughput, memory          |
| Large  | Elasticsearch    | ~5–10M     | Scaling, incremental cost   |

Benchmarks are located in `tests/benchmarks/` and run via `cargo bench`.

## Profiling Policy

- Profile before optimizing. Do not micro-optimize without flame graph evidence.
- Use `perf` / `cargo-flamegraph` for CPU; `heaptrack` or `dhat` for allocations.
- Benchmark on the full corpus, not toy inputs.
- Regressions above 10% in any tier are blocking for merges.
