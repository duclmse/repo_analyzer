# V1 Specification

V1 is the minimal shippable version of `repo-analyzer`.
It must do one thing well: scan a Java repository, persist a symbol index, evaluate complexity rules, and let users query the results.

## V1 Must

- Walk a Java repository and parse all `.java` files in parallel
- Extract classes, methods, and per-method metrics (cyclomatic complexity, cognitive complexity, nesting depth, line count, parameter count)
- Persist the index to an SQLite database at `.repo-analyzer/index.db`
- Support incremental rescans: only reparse files that changed since last run
- Evaluate metric rules (e.g. complexity > 15) and emit diagnostics
- Support fuzzy symbol search by class or method name
- Export diagnostics as SARIF 2.1
- Support incremental rescans that complete in < 50ms for a single changed file

## V1 CLI

### `repo-analyzer scan <repo-path>`

Walk the repository and print a summary table. Does not persist.

```
$ repo-analyzer scan ./spring-framework

Scanned 4823 files | 1,241,005 LOC in 0.87s

Top complex methods:
  AbstractBeanFactory.doGetBean           complexity=34  src/main/java/.../AbstractBeanFactory.java:412
  AnnotationUtils.findAnnotation          complexity=28  src/main/java/.../AnnotationUtils.java:201
  ...

Violations: 47 methods exceed complexity threshold (default: 15)
```

### `repo-analyzer index <repo-path>`

Parse and persist the full index to `.repo-analyzer/index.db`.
On subsequent runs, only changed files are reprocessed.

```
$ repo-analyzer index ./spring-framework

[1/3] Walking filesystem...     4823 files found
[2/3] Parsing (changed: 4823)... 0.85s
[3/3] Persisting index...        0.12s

Index written to .repo-analyzer/index.db
```

Second run after editing one file:
```
$ repo-analyzer index ./spring-framework

[1/3] Walking filesystem...     4823 files found
[2/3] Parsing (changed: 1)...   0.008s
[3/3] Persisting index...        0.002s

Index updated (1 file changed)
```

### `repo-analyzer check <repo-path> [--rules rules/]`

Run configured rules and print diagnostics.

```
$ repo-analyzer check ./spring-framework

ERROR AbstractBeanFactory.java:412  [complexity]  Method 'doGetBean' has cyclomatic complexity 34 (max: 15)
WARN  AnnotationUtils.java:201      [complexity]  Method 'findAnnotation' has cyclomatic complexity 28 (max: 15)
...

47 violations found.
```

### `repo-analyzer search <query>`

Fuzzy symbol search against the persisted index.

```
$ repo-analyzer search "BeanFactory"

ClassDecl  AbstractBeanFactory              org.springframework.beans.factory
ClassDecl  DefaultListableBeanFactory       org.springframework.beans.factory
MethodDecl AbstractBeanFactory.getBean      org.springframework.beans.factory:AbstractBeanFactory.java:89
...
```

### `repo-analyzer export --format sarif`

Export all diagnostics as SARIF 2.1 to stdout or a file.

```
$ repo-analyzer export --format sarif -o results.sarif
Exported 47 results to results.sarif
```

## V1 Rule Format

Rules live in `rules/` as YAML files.

### Metric Rule

```yaml
id: method-complexity
type: metric
metric: cyclomatic_complexity
operator: ">"
value: 15
severity: error
message: "Method '{method}' has cyclomatic complexity {value} (max: 15)"
```

### AST Pattern Rule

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

### Semantic Rule

```yaml
id: forbidden-import
type: semantic
kind: forbidden_import
pattern: "sun.*"
severity: error
message: "Do not use internal JDK APIs (sun.*)"
```

## V1 Performance Acceptance Criteria

| Benchmark            | Repository       | Target    |
|----------------------|------------------|-----------|
| Cold index           | Spring Framework | < 1s      |
| Warm rescan (1 file) | Spring Framework | < 50ms    |
| Fuzzy symbol search  | Spring Framework | < 5ms     |
| Diagnostics export   | Spring Framework | < 200ms   |
| Memory (cold index)  | Spring Framework | < 400MB   |

## V1 Test Acceptance Criteria

- Parser handles all fixtures in `tests/fixtures/java/` without errors
- Incremental rescan produces identical index to full rescan after single-file change
- Diagnostics for `tests/fixtures/java/ComplexMethod.java` match expected SARIF output
- SARIF output validates against the SARIF 2.1 JSON schema

## V1 Non-Goals

- Kotlin or Scala support
- Goto-definition / LSP server (deferred to Phase 6)
- Taint analysis or interprocedural dataflow
- Distributed or cloud operation
- AI-assisted suggestions

## Example Repository for Acceptance Testing

Primary: [Spring Framework](https://github.com/spring-projects/spring-framework)
- ~1M LOC Java
- Large class hierarchies, generics, annotations
- Representative of real enterprise codebases

Secondary (scale test): [Elasticsearch](https://github.com/elastic/elasticsearch)
- ~5M LOC Java
- Tests memory and throughput limits
