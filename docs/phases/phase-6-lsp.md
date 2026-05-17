# Phase 6 — LSP Backend

**Goal**: Provide IDE integration via the Language Server Protocol — diagnostics
push, goto-definition, find-references, and workspace symbol search.

**Depends on**: Phase 2 (persistent index), Phase 3 (symbol resolution), Phase 4
(symbol search), Phase 5 (diagnostics in DB)

**Unlocks**: end-user IDE integration (VS Code, IntelliJ, Neovim, etc.)

---

## Crates Introduced

| Crate | Role                                    |
| ----- | --------------------------------------- |
| `lsp` | LSP server binary and protocol handling |

## Crates Modified

| Crate     | Change                                                    |
| --------- | --------------------------------------------------------- |
| `storage` | Expose `goto_definition` and `find_references` query APIs |
| `cli`     | Add `lsp` subcommand to launch the server                 |

---

## LSP Features Implemented

| LSP Request / Notification        | Supported | Notes                           |
| --------------------------------- | --------- | ------------------------------- |
| `initialize`                      | Yes       | Declare capabilities            |
| `textDocument/publishDiagnostics` | Yes       | Push on open/save               |
| `textDocument/definition`         | Yes       | Goto class/method declaration   |
| `textDocument/references`         | Yes       | Find all call sites             |
| `workspace/symbol`                | Yes       | Fuzzy symbol search via Tantivy |
| `textDocument/didOpen`            | Yes       | Register file, push diagnostics |
| `textDocument/didSave`            | Yes       | Trigger incremental re-index    |
| `textDocument/didClose`           | Yes       | Unregister file                 |
| `textDocument/completion`         | No        | Deferred                        |
| `textDocument/rename`             | No        | Deferred                        |
| `textDocument/codeAction`         | No        | Deferred                        |

---

## Task Breakdown

### 1. LSP Crate Setup

Dependencies: `lsp-types`, `lsp-server` (or `tower-lsp`), `serde_json`,
`crossbeam-channel`.

Use `lsp-server` (low-level, sync) rather than `tower-lsp` (async) to stay
consistent with the no-async policy. `lsp-server` communicates over stdin/stdout
using the LSP wire protocol.

Binary: `repo-analyzer lsp` launches the server.

### 2. Server Initialization

On `initialize` request:

1. Read `rootUri` from client params → repository path
2. Open or create the SQLite index at `.repo-analyzer/index.db`
3. Open or create the Tantivy search index
4. If index is stale (any file changed since last run) → run incremental update
   in background thread
5. Respond with `ServerCapabilities`

```rust
ServerCapabilities {
    definition_provider: Some(OneOf::Left(true)),
    references_provider: Some(OneOf::Left(true)),
    workspace_symbol_provider: Some(OneOf::Left(true)),
    text_document_sync: Some(TextDocumentSyncCapability::Kind(
        TextDocumentSyncKind::INCREMENTAL
    )),
    ..Default::default()
}
```

### 3. Diagnostics Push

On `textDocument/didOpen` and `textDocument/didSave`:

1. Read diagnostics for the file from DB:
   `storage::diagnostics_for_file(file_id)`
2. Convert to `lsp_types::Diagnostic`
3. Send `textDocument/publishDiagnostics` notification

On `didSave`:

1. Trigger incremental re-index for the saved file (same pipeline as Phase 2)
2. Re-run rules for the file → update `diagnostics` table
3. Push updated diagnostics

Target: < 200ms from file save to diagnostics push.

### 4. `textDocument/definition`

Request: file URI + cursor position (line, character).

Implementation:

1. Find the word at cursor position (scan the source bytes for identifier
   boundary)
2. Look up the identifier in `storage::lookup_class(name)` and
   `storage::lookup_method(name, optional_class)`
3. Return `Location { uri, range }` for each match

```rust
// New storage API
pub fn lookup_definition(
    repo: &Repository,
    name: &str,
    file_hint: Option<FileId>,   // caller's file for disambiguation
) -> Result<Vec<DefinitionLocation>>;

pub struct DefinitionLocation {
    pub file_path:  String,
    pub start_line: u32,
    pub end_line:   u32,
}
```

Multiple results (overloaded method names) → return all, let client pick.

### 5. `textDocument/references`

Request: file URI + cursor position.

Implementation:

1. Identify symbol name at cursor
2. Query `method_calls` table: `WHERE callee_name = ?`
3. For class references: query `class_refs` and `file_deps`
4. Return list of `Location`

```rust
pub fn find_references(
    repo: &Repository,
    name: &str,
) -> Result<Vec<ReferenceLocation>>;
```

Note: references are approximate (name-only from Phase 3). No type-based
disambiguation. This is the expected semantic-lite limitation.

### 6. `workspace/symbol`

Request: query string from client.

Implementation:

1. Call `search::fuzzy_search(query, 20)`
2. Resolve file paths from `file_id` via SQLite
3. Return `Vec<SymbolInformation>`

```rust
lsp_types::SymbolInformation {
    name:     hit.symbol,
    kind:     to_lsp_symbol_kind(hit.kind),
    location: Location { uri, range },
    container_name: Some(hit.package),
}
```

### 7. File Watcher

The LSP server registers a file watcher for `**/*.java` changes via
`workspace/didChangeWatchedFiles`.

On change events:

1. Classify changed files (fingerprint check)
2. Run incremental re-index
3. Re-run rules
4. Push updated diagnostics

### 8. `cli lsp` Subcommand

```
repo-analyzer lsp [--log-file <path>]
```

Launches the LSP server reading from stdin / writing to stdout (standard LSP
wire protocol). `--log-file` redirects `tracing` output to a file (never to
stdout, which is reserved for LSP).

### 9. VS Code Extension (Optional, Post-Phase-6)

Thin VS Code extension `.vsix` that launches `repo-analyzer lsp` and wires it to
the built-in LSP client. Out of scope for Phase 6 itself — the server must work
with any LSP client.

---

## Test Plan

### Unit Tests (`lsp` crate)

- `test_initialize_returns_capabilities`: send `initialize`, assert response
  includes `definitionProvider`
- `test_did_save_triggers_diagnostic_push`: mock storage returning 1 diagnostic,
  assert `publishDiagnostics` sent
- `test_definition_request_resolves`: mock storage returning known location,
  assert correct `Location` in response
- `test_references_request`: mock `method_calls` rows, assert correct locations
  returned
- `test_workspace_symbol`: mock search returning 3 hits, assert 3
  `SymbolInformation` in response

### Integration Tests

- `test_full_lsp_session`: spin up real LSP server on fixture repo, send
  sequence: initialize → didOpen → definition request → shutdown; assert all
  responses valid
- `test_diagnostics_pushed_on_save`: initialize with fixture repo, simulate file
  save, assert diagnostics notification contains expected violations
- `test_goto_definition_known_class`: cursor on class name usage → returns
  definition location in correct file

### Benchmarks

- `bench_diagnostics_push_latency`: time from `didSave` to `publishDiagnostics`
  → < 200ms
- `bench_workspace_symbol_latency`: time for `workspace/symbol` query → < 5ms
- `bench_goto_definition_latency`: time for `textDocument/definition` → < 2ms

---

## Acceptance Criteria

- [ ] `repo-analyzer lsp` starts without error and responds to `initialize`
- [ ] Goto-definition resolves class and method declarations in Spring Framework
      fixtures
- [ ] Find-references returns all call sites for a method name
- [ ] Workspace symbol search returns ranked results < 5ms
- [ ] Diagnostics are pushed within 200ms of `didSave`
- [ ] Works with `neovim` LSP client and VS Code via `lsp-client` extension
- [ ] `cargo test` passes all new and existing tests

---

## Key Design Decisions

**`lsp-server` over `tower-lsp`**: avoids pulling in tokio. `lsp-server` is
synchronous and message-loop based — consistent with the no-async-runtime
policy.

**No re-parsing in LSP layer**: the LSP server never calls `frontend-java`. It
only reads from the persistent index. Incremental re-index on save uses the same
Phase 2 pipeline (which does parse) but is triggered from the same writer
thread, not from the LSP handler directly.

**Diagnostics from DB**: on file open or save, diagnostics are fetched from
SQLite, not computed on demand. This keeps response latency predictable. Rule
evaluation happens in the indexer, not the LSP handler.

**Approximate references**: find-references is name-based. Users are informed
this is semantic-lite — no type-based disambiguation. Precision improves if
Phase 3 inheritance data narrows candidates.

**Tracing to file, never stdout**: LSP uses stdout as the wire transport. Any
accidental write to stdout corrupts the session. All logging must go to stderr
or a log file.

**Background re-index on initialize**: if the index is stale on startup, trigger
a background incremental update. The server is usable immediately (reads from
existing index); fresh diagnostics arrive as the background update completes.
