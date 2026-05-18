# Phase 5 — Rule Engine and Diagnostics

**Goal**: Evaluate configurable rules against the indexed repository; emit
diagnostics and SARIF 2.1 output.

**Depends on**: Phase 2 (metrics in SQLite), Phase 3 (semantic data for
import/layer rules), Phase 1 (AST pattern rules need tree-sitter queries)

**Unlocks**: Phase 6 (LSP pushes diagnostics from the rule engine)

---

## Crates Introduced

| Crate   | Role                                                    |
| ------- | ------------------------------------------------------- |
| `rules` | Rule loading, evaluation engine, diagnostics collection |

## Crates Modified

| Crate     | Change                                                                  |
| --------- | ----------------------------------------------------------------------- |
| `storage` | Add `diagnostics` table; `store_diagnostics` / `clear_file_diagnostics` |
| `cli`     | Add `check` and `export` subcommands                                    |

---

## Rule Types

### 1. Metric Rule

Compares a stored numeric metric against a threshold. Evaluated entirely from
SQLite — no re-parsing required.

```yaml
id: method-too-complex
type: metric
metric: cyclomatic_complexity # | cognitive_complexity | line_count | param_count | max_nesting
operator: ">" # | ">=" | "<" | "<=" | "==" | "!="
value: 15
severity: error
message: "Method '{method}' has cyclomatic complexity {value} (threshold: 15)"
```

Supported metrics: `cyclomatic_complexity`, `cognitive_complexity`,
`line_count`, `param_count`, `max_nesting`.

### 2. AST Pattern Rule

Backed by a tree-sitter query. Evaluated by re-querying the source file.

```yaml
id: empty-catch
type: ast_pattern
language: java
query: |
  (catch_clause
    body: (block . "}") @empty.catch)
capture: empty.catch
severity: warning
message: "Empty catch block silences exceptions"
```

Query is compiled once at rule load. Evaluation requires reading the source file
(mmap).

### 3. Semantic Rule

Evaluated from stored import/class relationship data in SQLite — no re-parsing.

```yaml
id: forbidden-import
type: semantic
kind: forbidden_import
pattern: "sun.*"
severity: error
message: "Do not use internal JDK APIs matching '{pattern}'"
```

```yaml
id: layer-violation
type: semantic
kind: layer_violation
from_package_pattern: "*.controller.*"
to_package_pattern: "*.repository.*"
severity: error
message: "Controller must not directly import Repository layer"
```

---

## Task Breakdown

### 1. Rule Loading

```rust
pub struct RuleSet {
    pub metric:   Vec<MetricRule>,
    pub pattern:  Vec<AstPatternRule>,
    pub semantic: Vec<SemanticRule>,
}

pub fn load_rules(dir: &Path) -> Result<RuleSet>;
```

- Load all `.yaml` / `.yml` files from `dir`
- Compile tree-sitter queries for all `ast_pattern` rules at load time
- Fail fast if any query fails to compile
- Cache compiled `Query` objects in `AstPatternRule.query: Arc<Query>`

### 2. Metric Rule Evaluation

```rust
pub fn eval_metric_rules(
    rules: &[MetricRule],
    repo: &Repository,
) -> Result<Vec<Diagnostic>>;
```

Implementation: single SQL query per rule:

```sql
SELECT m.id, m.method_name, m.start_line, m.end_line,
       m.cyclomatic_complexity, c.file_id
FROM methods m
JOIN classes c ON m.class_id = c.id
WHERE m.cyclomatic_complexity > ?
```

No re-parsing. Pure SQL evaluation.

### 3. AST Pattern Rule Evaluation

```rust
pub fn eval_pattern_rules(
    rules: &[AstPatternRule],
    files: &[(FileId, &Path)],
    queries: &JavaQuerySet,
) -> Result<Vec<Diagnostic>>;
```

For each file, for each pattern rule:

1. mmap source file
2. Re-parse with tree-sitter (tree is local, dropped after use)
3. Run compiled pattern query
4. Each capture in the named capture group → one `Diagnostic`

Only re-parses files if any `ast_pattern` rules are active. Skips re-parse if
only metric rules defined.

### 4. Semantic Rule Evaluation

**Forbidden import:**

```sql
SELECT f.id, f.path, i.import_name
FROM imports i
JOIN files f ON i.file_id = f.id
WHERE i.import_name LIKE ?   -- pattern converted to SQL LIKE glob
```

**Layer violation:**

```sql
SELECT f.id, dep.path as dep_path
FROM file_deps fd
JOIN files f   ON fd.file_id    = f.id
JOIN files dep ON fd.depends_on = dep.id
WHERE f.path LIKE ? AND dep.path LIKE ?
```

Store `imports` in a separate table (populated in Phase 3 parsing or added now):

```sql
CREATE TABLE imports (
    id          INTEGER PRIMARY KEY,
    file_id     INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    import_name TEXT    NOT NULL
);
CREATE INDEX idx_imports_name ON imports(import_name);
```

### 5. Diagnostics Persistence

```sql
CREATE TABLE diagnostics (
    id         INTEGER PRIMARY KEY,
    file_id    INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    rule_id    TEXT    NOT NULL,
    severity   TEXT    NOT NULL,
    start_line INTEGER NOT NULL,
    end_line   INTEGER NOT NULL,
    start_byte INTEGER NOT NULL,
    end_byte   INTEGER NOT NULL,
    message    TEXT    NOT NULL
);
```

On each `check` run:

1. Clear existing diagnostics for the affected files
2. Run all rule types
3. Persist new diagnostics batch

### 6. `cli check` Subcommand

```
repo-analyzer check <repo-path> [--rules <dir>] [--severity error|warning|info]
```

Output:

```
$ repo-analyzer check ./spring-framework

ERROR  AbstractBeanFactory.java:412   [method-too-complex]   complexity=34
WARN   DataUtils.java:88              [empty-catch]          Empty catch block silences exceptions
ERROR  UserController.java:14         [layer-violation]      Controller imports Repository directly

3 errors, 1 warning found.
Exit code: 1 (errors present)
```

Exit code:

- `0` if no violations at `error` severity
- `1` if any `error` violations

### 7. `cli export --format sarif`

```
repo-analyzer export --format sarif [--output results.sarif]
```

SARIF 2.1 structure:

```json
{
  "$schema": "https://schemastore.azurewebsites.net/schemas/json/sarif-2.1.0.json",
  "version": "2.1.0",
  "runs": [{
    "tool": {
      "driver": {
        "name": "repo-analyzer",
        "version": "0.1.0",
        "rules": [ { "id": "method-too-complex", "shortDescription": {...} } ]
      }
    },
    "results": [{
      "ruleId": "method-too-complex",
      "level": "error",
      "message": { "text": "Method 'doGetBean' has cyclomatic complexity 34" },
      "locations": [{
        "physicalLocation": {
          "artifactLocation": { "uri": "file:///path/to/AbstractBeanFactory.java" },
          "region": { "startLine": 412, "endLine": 445 }
        }
      }]
    }]
  }]
}
```

Serialize with `serde_json`. No external SARIF library needed.

---

## Test Plan

### Fixtures

Add to `tests/fixtures/java/`:

| File                   | Purpose                                      |
| ---------------------- | -------------------------------------------- |
| `ComplexMethod.java`   | Known complexity=18 (already exists)         |
| `EmptyCatch.java`      | Known empty catch pattern                    |
| `ForbiddenImport.java` | `import sun.misc.Unsafe`                     |
| `LayerViolation.java`  | Controller class importing Repository        |
| `CleanMethod.java`     | No violations — tests false-positive absence |

Add rule files to `tests/fixtures/rules/`:

- `complexity.yaml`
- `empty-catch.yaml`
- `forbidden-import.yaml`

### Unit Tests

- `test_metric_rule_fires`: `ComplexMethod.java` indexed → `check` emits
  diagnostic
- `test_metric_rule_clean`: `CleanMethod.java` → no diagnostic
- `test_pattern_rule_fires`: `EmptyCatch.java` → empty-catch diagnostic with
  correct line
- `test_forbidden_import_fires`: `ForbiddenImport.java` → error diagnostic
- `test_rule_load_invalid_query_fails_fast`: `.yaml` with broken `.scm` →
  `load_rules` returns `Err`
- `test_message_template_substitution`: `{method}` and `{value}` substituted
  correctly

### Integration Tests

- `test_sarif_validates`: export SARIF, validate against SARIF 2.1 JSON schema
- `test_exit_code_on_error`: `check` with error violation → exit code 1
- `test_exit_code_clean`: `check` with no violations → exit code 0
- `test_incremental_diagnostics_updated`: change file, re-index, re-check → only
  new diagnostics present

### Benchmarks

- `bench_metric_eval_1m_loc`: evaluate all metric rules on 1M LOC index → <
  200ms
- `bench_sarif_export_1k_results`: serialize 1000 diagnostics to SARIF → < 50ms

---

## Acceptance Criteria

- [x] `repo-analyzer check` produces correct diagnostics for all fixture files
- [x] SARIF output passes JSON schema validation
- [x] Metric rules evaluated from DB only — no file re-parsing
- [x] AST pattern rules only re-parse when pattern rules are active
- [x] Exit code 1 when error-level violations exist
- [x] Rule loading fails fast with clear error on invalid query syntax
- [x] `cargo test` passes all new and existing tests

---

## Key Design Decisions

**No re-parsing for metric rules**: all numeric metrics are in SQLite. A
complexity check is a SQL `WHERE` clause — zero file IO.

**Re-parse only for pattern rules**: AST pattern rules need the source tree.
Only trigger re-parse when at least one `ast_pattern` rule is loaded. Gate this
explicitly so pure-metric configs stay fast.

**Rule evaluation is stateless per-file**: rules do not share state across files
in V1. No cross-file rule logic — that's deferred with taint analysis.

**SARIF serialized manually**: do not import a SARIF library crate. The schema
is simple enough to express with `serde_json` structs. Avoids a large
dependency.

**Diagnostics stored in DB**: storing diagnostics enables the LSP phase to push
them without re-evaluating rules on every file open. Rules run at `check` /
`index` time; LSP reads from DB.

---

## Implementation Notes

**`imports` table required for forbidden_import (schema V3)**: The Phase 3
writer stored import strings only as resolved `file_deps` rows (import → class
lookup). Raw import FQNs like `sun.misc.Unsafe` were discarded after the
resolution attempt. To support `forbidden_import` rules, all raw import strings
must be persisted separately. A new `imports` table (V3 migration) stores every
import from every file; the writer now inserts into both `imports` and
`file_deps`. Existing v2 DBs are migrated automatically on next `index` run.

**`Repository::conn` made `pub` for cross-crate test access**: The storage crate
previously used `pub(crate)` for `Repository::conn`. Rules crate integration
tests need to seed data directly (e.g. inserting imports or methods with known
metrics). Making `conn` public avoids a second in-memory DB helper crate or
exposing a broad `execute` escape hatch.

**Tree-sitter types stay in `frontend-java` via `PatternQuery` opaque type**:
The rules crate never sees `tree_sitter::Query`. Instead,
`frontend_java::PatternQuery` wraps the compiled query and a pinned capture
index. `PatternQuery::compile` validates both the query syntax and the capture
name at load time, satisfying the fail-fast spec requirement.
`PatternQuery::eval` runs the query against source bytes using the existing
thread-local parser.

**Empty-block tree-sitter pattern uses literal `{` / `}` anchors**: The spec's
example pattern `(catch_clause body: (block . "}"))` uses an anchor notation
that doesn't translate directly to tree-sitter 0.22. The working pattern is
`(catch_clause (block "{" . "}") @empty.catch)`, where `"{"` and `"}"` match the
unnamed brace tokens and `.` between them requires adjacency (no intervening
children). Comments inside a `{ // comment }` are not AST nodes, so both blocks
in `EmptyCatch.java` match correctly.

**`forbidden_import` pattern uses SQL LIKE after glob conversion**: Rule YAML
uses `sun.*` (glob syntax). The loader converts `*` → `%` before storing the
pattern, so the DB query uses standard SQL `LIKE`. The `imports` table stores
the raw FQN; the LIKE pattern matches sub-namespaces naturally (e.g., `sun.%`
matches `sun.misc.Unsafe` and `sun.reflect.Method`).

**`layer_violation` joins through `packages` table**: The spec's example SQL
joins `files.path` against the package pattern with LIKE. File paths use `/`
separators whereas Java packages use `.`. To avoid mismatch, the implementation
joins through the `packages` table (package names use `.`) and matches package
names with `LIKE`. This means the rule only fires for imports that resolved to a
known class in the repo (unresolved external deps are not in `file_deps`).

**SARIF serialized with hand-rolled serde structs**: No external SARIF crate is
used. Serializing with `serde_json` + typed Rust structs produces valid 2.1.0
output. `start_line` and `end_line` are clamped to ≥ 1 in the SARIF output
(SARIF regions are 1-based; diagnostic rows may store 0 for rules without line
precision, e.g., semantic rules).

**`check` exits with code 1 via `process::exit`**: The normal `main` error
handling path returns `()` on success. For the clean-but-nonzero exit case
(errors found but no program error), `check` returns a `bool` and `main` calls
`std::process::exit(1)`. This avoids conflating a clean "found violations" exit
with an infrastructure error exit.

**`serde_yaml` crate note**: `serde_yaml 0.9` is marked deprecated upstream (the
author has archived it). It still compiles cleanly and is the de facto standard
for YAML in Rust. If migration to `serde_yml` or another crate is needed, the
deserialization is isolated in `rules::load_rules` and the change is one-file.

**`glob_to_sql_like` must escape `%` and `_` before converting `*`**: SQL LIKE
treats `%` and `_` as wildcards. A Java import like `a._b.C` would silently
match any single character at `_` if the raw string were passed directly. The
converter escapes pre-existing `%` → `\%` and `_` → `\_` first, then converts
`*` → `%`. All LIKE queries that use this output must include `ESCAPE '\\'` in
their SQL clause.

**`eval_pattern_rules` re-parses N×M times (bottleneck)**: With N active
`ast_pattern` rules and M indexed files, `PatternQuery::eval` re-parses source
bytes once per (file, rule) pair — N×M total parses. For large codebases with
many pattern rules this is the dominant cost. A future improvement would parse
each file once and run all queries against the same `Tree` (requires adding a
batch-eval API to `PatternQuery` or exposing the parsed tree, which would break
the tree-sitter boundary invariant without a redesign).

**`check` requires an existing index**: The command now returns
`CheckError::NoIndex` if the DB file does not exist, instead of silently
creating an empty database and reporting zero violations. This prevents
false-clean results when the user has not run `index` first.

**`clear_file_diagnostics` added for LSP incremental re-checks**: The spec
mentioned `clear_file_diagnostics` as a future API for Phase 6. It is
implemented in `storage` (but not called by the CLI `check` command, which uses
`clear_all_diagnostics`). LSP handlers can call it to replace diagnostics for a
single freshly-analysed file without disturbing results for other files.
