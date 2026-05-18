use ra_core::{ClassId, FileFingerprint, FileId, MethodId, PackageId, SymbolId, TypeId};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

// ── Ranges ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TextRange {
    pub start_byte: u32,
    pub end_byte:   u32,
    pub start_line: u32,
    pub end_line:   u32,
}

impl TextRange {
    pub fn line_count(&self) -> u32 {
        self.end_line.saturating_sub(self.start_line) + 1
    }
}

// ── Metrics ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MethodMetrics {
    pub line_count:              u32,
    pub cyclomatic_complexity:   u32,
    pub cognitive_complexity:    u32,
    pub max_nesting_depth:       u8,
    pub parameter_count:         u8,
}

// ── Enums ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClassKind {
    Class,
    Interface,
    Enum,
    Record,
    Annotation,
}

impl ClassKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ClassKind::Class      => "class",
            ClassKind::Interface  => "interface",
            ClassKind::Enum       => "enum",
            ClassKind::Record     => "record",
            ClassKind::Annotation => "annotation",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Visibility {
    Public,
    Protected,
    Package,
    Private,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Severity {
    Error,
    Warning,
    Info,
    Hint,
}

// ── Phase 3: cross-reference types ───────────────────────────────────────────

/// Whether a class reference is an `extends` or `implements` relationship.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClassRefKind {
    Extends,
    Implements,
}

/// A name-based reference from one class to another (extends / implements).
/// `target_name` is the simple identifier as written in source — not resolved
/// to a fully-qualified name.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClassRef {
    pub from_class:  ClassId,
    pub target_name: SymbolId,
    pub kind:        ClassRefKind,
}

/// A method invocation site captured during extraction.
/// `from_method` is the `MethodId` of the enclosing method (file-globally
/// unique within the extracted `FileIR`).
/// `callee_name` is the method name only — receiver type is not resolved.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MethodCallSite {
    pub from_method: MethodId,
    pub callee_name: SymbolId,
    pub span:        TextRange,
}

// ── IR structs ───────────────────────────────────────────────────────────────

/// Extracted representation of a single Java method or constructor.
/// All string data is interned — resolve via `Interner`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MethodIR {
    pub id:             MethodId,
    pub class:          ClassId,
    pub name:           SymbolId,
    pub return_type:    TypeId,
    pub parameters:     SmallVec<[TypeId; 4]>,
    pub metrics:        MethodMetrics,
    pub span:           TextRange,
    pub is_constructor: bool,
    pub visibility:     Visibility,
}

/// Extracted representation of a Java class/interface/enum/record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClassIR {
    pub id:         ClassId,
    pub file:       FileId,
    pub package:    Option<PackageId>,
    pub name:       SymbolId,
    pub kind:       ClassKind,
    pub superclass: Option<TypeId>,
    pub interfaces: SmallVec<[TypeId; 4]>,
    pub methods:    Vec<MethodIR>,
    pub span:       TextRange,
}

/// All extracted data for a single Java source file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileIR {
    pub id:           FileId,
    pub path:         SymbolId,
    pub package:      Option<PackageId>,
    pub imports:      SmallVec<[SymbolId; 8]>,
    pub classes:      Vec<ClassIR>,
    pub fingerprint:  FileFingerprint,
    /// Extends / implements relationships extracted from this file.
    pub class_refs:   Vec<ClassRef>,
    /// Method invocation sites extracted from this file.
    pub method_calls: Vec<MethodCallSite>,
}

/// An emitted analysis finding. Used by the rule engine (Phase 5).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub file:     FileId,
    pub range:    TextRange,
    pub rule_id:  SymbolId,
    pub message:  SymbolId,
}
