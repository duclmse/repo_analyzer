# Query Engine

This document covers how tree-sitter queries are used for extraction, and how the Tantivy search index is structured.

## Tree-sitter Query Strategy

### Core Policy

- Use tree-sitter queries for all targeted extraction. Avoid full recursive CST traversal.
- All queries are compiled once at process startup and stored in a global registry.
- Queries are read-only after compilation; shared across threads via `Arc`.

### Query Compilation

```rust
// frontend-common: compiled once, never re-parsed
pub struct JavaQuerySet {
    pub class_decl:  Query,
    pub method_decl: Query,
    pub imports:     Query,
    pub complexity:  Query,
    pub catch_empty: Query,
}

impl JavaQuerySet {
    pub fn compile(lang: Language) -> Result<Self> { ... }
}
```

Queries live in `queries/java/` as `.scm` files:

```
queries/
└── java/
    ├── classes.scm
    ├── methods.scm
    ├── imports.scm
    ├── complexity.scm
    └── patterns/
        └── empty_catch.scm
```

### Extraction Queries

**Class declarations** (`classes.scm`):

```scheme
(class_declaration
  name: (identifier) @class.name
  superclass: (superclass (type_identifier) @class.superclass)?
  interfaces: (super_interfaces (type_list (type_identifier) @class.interface))*) @class.decl

(interface_declaration
  name: (identifier) @class.name) @class.decl

(enum_declaration
  name: (identifier) @class.name) @class.decl

(record_declaration
  name: (identifier) @class.name) @class.decl
```

**Method declarations** (`methods.scm`):

```scheme
(method_declaration
  name: (identifier) @method.name
  parameters: (formal_parameters) @method.params
  body: (block) @method.body) @method.decl

(constructor_declaration
  name: (identifier) @method.name
  parameters: (formal_parameters) @method.params
  body: (constructor_body) @method.body) @method.decl
```

**Imports** (`imports.scm`):

```scheme
(import_declaration
  (scoped_identifier) @import.name)
```

**Complexity contributors** (`complexity.scm`):

```scheme
[
  (if_statement)
  (for_statement)
  (enhanced_for_statement)
  (while_statement)
  (do_statement)
  (catch_clause)
  (switch_label)
  (conditional_expression)
  (&&)
  (||)
] @complexity.node
```

### Extraction Pipeline

```
mmap'd file bytes
    ↓
parser.parse(bytes, None)  -- tree-sitter parse
    ↓
QueryCursor::matches(query, root_node, bytes)
    ↓
capture iteration (streaming, no full materialization)
    ↓
IR construction (IDs from interner, no heap strings)
```

Never call `node.to_sexp()` or collect all nodes into a `Vec` for traversal.

## Tantivy Search Index

### Purpose

Tantivy is used only for text search — not as a metadata store.

| Use case              | Use Tantivy | Use SQLite |
|-----------------------|-------------|------------|
| Fuzzy symbol search   | Yes         | No         |
| Prefix symbol lookup  | Yes         | No         |
| Repository text grep  | Yes         | No         |
| Method metrics query  | No          | Yes        |
| Diagnostic lookup     | No          | Yes        |
| Class hierarchy walk  | No          | Yes        |

### Schema

```rust
pub fn build_schema() -> Schema {
    let mut builder = Schema::builder();
    builder.add_text_field("symbol",   TEXT | STORED);
    builder.add_text_field("kind",     STRING | STORED);   // class|method|field
    builder.add_text_field("fqn",      STRING | STORED);   // fully-qualified name
    builder.add_u64_field("file_id",   STORED | FAST);
    builder.add_u64_field("class_id",  STORED | FAST);
    builder.add_u64_field("method_id", STORED | FAST);
    builder.build()
}
```

### Indexing

- One Tantivy document per symbol (class or method).
- Index updated in the same batch pipeline as SQLite, after DB write succeeds.
- Index commit happens once per batch, not per document.

### Search APIs

```rust
// Fuzzy symbol search: returns (symbol_name, kind, file_id, entity_id)
pub fn fuzzy_search(index: &Index, query: &str, limit: usize) -> Result<Vec<SymbolHit>>;

// Prefix search for autocomplete
pub fn prefix_search(index: &Index, prefix: &str, limit: usize) -> Result<Vec<SymbolHit>>;

// Full-text search across code/comments
pub fn text_search(index: &Index, query: &str, limit: usize) -> Result<Vec<TextHit>>;
```

Callers resolve `file_id` / `entity_id` against SQLite for full metadata.

## Rule-Driven AST Queries

Rules of type `ast_pattern` provide a `.scm` snippet as their matcher.
The rule engine compiles these at rule load time and caches them by rule ID.

```rust
pub struct AstPatternRule {
    pub id:      String,
    pub query:   Arc<Query>,       // compiled once
    pub capture: String,           // which capture triggers the diagnostic
    pub message: String,
}
```

Rules are evaluated per-file immediately after IR extraction, before DB write.
