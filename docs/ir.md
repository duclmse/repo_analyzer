# IR (Intermediate Representation)

The IR is the canonical internal representation of extracted code semantics.
CST nodes from tree-sitter must never cross the frontend boundary.

## Design Principles

- All IR structs are immutable after construction.
- No `String` fields — use `SymbolId` (interned) or `FileId` everywhere.
- Compact integer IDs over heap pointers.
- IR changes require migration planning (see [storage.md](storage.md)).
- IR must be append-friendly: adding new optional fields is safe; removing or reordering is not.

## ID Types

```rust
// Defined in `core` crate
pub struct FileId(u32);
pub struct ClassId(u32);
pub struct MethodId(u32);
pub struct SymbolId(u32);   // interned string
pub struct TypeId(u32);     // interned type descriptor
pub struct PackageId(u32);  // interned package name
```

All IDs are `Copy`, `Eq`, `Hash`. Never store raw strings in IR structs.

## Core IR Structs

### FileIR

```rust
pub struct FileIR {
    pub id: FileId,
    pub path: SymbolId,
    pub package: Option<PackageId>,
    pub imports: SmallVec<[SymbolId; 8]>,
    pub classes: Vec<ClassId>,
    pub fingerprint: FileFingerprint,
}
```

### ClassIR

```rust
pub struct ClassIR {
    pub id: ClassId,
    pub file: FileId,
    pub package: PackageId,
    pub name: SymbolId,
    pub kind: ClassKind,           // Class | Interface | Enum | Record | Annotation
    pub superclass: Option<TypeId>,
    pub interfaces: SmallVec<[TypeId; 4]>,
    pub methods: Vec<MethodId>,
    pub span: TextRange,
}

pub enum ClassKind { Class, Interface, Enum, Record, Annotation }
```

### MethodIR

```rust
pub struct MethodIR {
    pub id: MethodId,
    pub class: ClassId,
    pub name: SymbolId,
    pub return_type: TypeId,
    pub parameters: SmallVec<[TypeId; 4]>,
    pub metrics: MethodMetrics,
    pub span: TextRange,
    pub is_constructor: bool,
    pub visibility: Visibility,
}

pub enum Visibility { Public, Protected, Package, Private }
```

### MethodMetrics

```rust
pub struct MethodMetrics {
    pub line_count: u32,
    pub cyclomatic_complexity: u32,
    pub cognitive_complexity: u32,
    pub max_nesting_depth: u8,
    pub parameter_count: u8,
}
```

### Diagnostic

```rust
pub struct Diagnostic {
    pub severity: Severity,
    pub file: FileId,
    pub range: TextRange,
    pub rule_id: SymbolId,
    pub message: SymbolId,
}

pub enum Severity { Error, Warning, Info, Hint }
```

### TextRange

```rust
pub struct TextRange {
    pub start_byte: u32,
    pub end_byte: u32,
    pub start_line: u32,
    pub end_line: u32,
}
```

### FileFingerprint

```rust
pub struct FileFingerprint {
    pub size: u64,
    pub modified: u64,
    pub hash: [u8; 32],  // BLAKE3
}
```

## Semantic-Lite Support Matrix

| Feature               | Support       | Notes                              |
|-----------------------|---------------|------------------------------------|
| Packages              | Full          |                                    |
| Imports               | Full          | unresolved names stored as SymbolId |
| Inheritance           | Shallow       | name only, no transitive closure   |
| Interfaces            | Shallow       | name only                          |
| Annotations           | Metadata only | name captured, args not evaluated  |
| Method references     | Approximate   | invocation site only               |
| Overload resolution   | Partial       | name match, no type inference      |
| Generics              | Shallow       | erased to base type                |
| Compiler equivalence  | No            | non-goal                           |

## IR Stability Rules

1. Do not remove or rename existing fields without a storage migration.
2. New optional fields (`Option<T>`) are safe to add.
3. CST types (`tree_sitter::Node`, raw byte ranges keyed to original source) must never appear in IR structs.
4. IR structs must be serializable via `serde` + `rmp-serde` for persistence.
