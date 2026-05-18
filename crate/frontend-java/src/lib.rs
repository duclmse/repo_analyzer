use std::cell::RefCell;
use std::path::Path;

use ra_core::{ClassId, FileFingerprint, FileId, Interner, MethodId, PackageId, SymbolId, TypeId};
use ra_ir::{
    ClassIR, ClassKind, ClassRef, ClassRefKind, FileIR, MethodCallSite, MethodIR, MethodMetrics,
    TextRange, Visibility,
};
use smallvec::SmallVec;
use tree_sitter::{Language, Node, Parser, Query, QueryCursor};

// ── Error ────────────────────────────────────────────────────────────────────

#[derive(Debug, thiserror::Error)]
pub enum JavaError {
    #[error("tree-sitter failed to parse (returned None)")]
    ParseFailed,
    #[error("query compilation error: {0}")]
    QueryCompile(#[from] tree_sitter::QueryError),
    #[error("capture '{0}' not found in query")]
    CaptureNotFound(String),
    #[error("UTF-8 error in source: {0}")]
    Utf8(#[from] std::str::Utf8Error),
}

// ── Pattern matching ──────────────────────────────────────────────────────────

/// A single match location returned by a pattern query.
#[derive(Debug, Clone)]
pub struct PatternMatch {
    pub start_line: u32,
    pub end_line:   u32,
    pub start_byte: u32,
    pub end_byte:   u32,
}

/// A compiled tree-sitter query with a pinned capture group.
/// Opaque to callers outside this crate — tree-sitter types stay here.
pub struct PatternQuery {
    query:       Query,
    capture_idx: u32,
}

impl PatternQuery {
    /// Compile `query_str` and resolve `capture_name` to an index.
    /// Fails fast if the query is syntactically invalid or the capture is missing.
    pub fn compile(query_str: &str, capture_name: &str) -> Result<Self, JavaError> {
        let lang  = tree_sitter_java::language();
        let query = Query::new(&lang, query_str)?;
        let capture_idx = query
            .capture_index_for_name(capture_name)
            .ok_or_else(|| JavaError::CaptureNotFound(capture_name.to_owned()))?;
        Ok(Self { query, capture_idx })
    }

    /// Run the compiled query against `source` bytes and return every match for
    /// the pinned capture group.
    pub fn eval(&self, source: &[u8]) -> Result<Vec<PatternMatch>, JavaError> {
        let tree = PARSER.with(|cell| {
            cell.borrow_mut().parse(source, None).ok_or(JavaError::ParseFailed)
        })?;
        let root = tree.root_node();
        let mut cursor = QueryCursor::new();
        let mut out = Vec::new();
        for qm in cursor.matches(&self.query, root, source) {
            for cap in qm.captures {
                if cap.index == self.capture_idx {
                    out.push(PatternMatch {
                        start_line: cap.node.start_position().row as u32,
                        end_line:   cap.node.end_position().row as u32,
                        start_byte: cap.node.start_byte() as u32,
                        end_byte:   cap.node.end_byte() as u32,
                    });
                }
            }
        }
        Ok(out)
    }
}

// ── Query set ────────────────────────────────────────────────────────────────

pub struct JavaQuerySet {
    pub packages:   Query,
    pub imports:    Query,
    pub classes:    Query,
    pub methods:    Query,
    pub complexity: Query,
    pub calls:      Query,
    // Capture index caches
    pkg_name_idx:        u32,
    import_decl_idx:     u32,
    class_decl_idx:      u32,
    class_name_idx:      u32,
    method_decl_idx:     u32,
    method_name_idx:     u32,
    complexity_node_idx: u32,
    call_name_idx:       u32,
    call_site_idx:       u32,
}

impl JavaQuerySet {
    pub fn new(lang: &Language) -> Result<Self, JavaError> {
        let packages   = Query::new(lang, include_str!("../../queries/java/packages.scm"))?;
        let imports    = Query::new(lang, include_str!("../../queries/java/imports.scm"))?;
        let classes    = Query::new(lang, include_str!("../../queries/java/classes.scm"))?;
        let methods    = Query::new(lang, include_str!("../../queries/java/methods.scm"))?;
        let complexity = Query::new(lang, include_str!("../../queries/java/complexity.scm"))?;
        let calls      = Query::new(lang, include_str!("../../queries/java/calls.scm"))?;

        let pkg_name_idx   = packages.capture_index_for_name("package.name")
            .expect("package.name capture in packages.scm");
        let import_decl_idx = imports.capture_index_for_name("import.decl")
            .expect("import.decl capture in imports.scm");
        let class_decl_idx  = classes.capture_index_for_name("class.decl")
            .expect("class.decl capture in classes.scm");
        let class_name_idx  = classes.capture_index_for_name("class.name")
            .expect("class.name capture in classes.scm");
        let method_decl_idx = methods.capture_index_for_name("method.decl")
            .expect("method.decl capture in methods.scm");
        let method_name_idx = methods.capture_index_for_name("method.name")
            .expect("method.name capture in methods.scm");
        let complexity_node_idx = complexity.capture_index_for_name("complexity.node")
            .expect("complexity.node capture in complexity.scm");
        let call_name_idx = calls.capture_index_for_name("call.name")
            .expect("call.name capture in calls.scm");
        let call_site_idx = calls.capture_index_for_name("call.site")
            .expect("call.site capture in calls.scm");

        Ok(Self {
            packages, imports, classes, methods, complexity, calls,
            pkg_name_idx, import_decl_idx,
            class_decl_idx, class_name_idx,
            method_decl_idx, method_name_idx,
            complexity_node_idx,
            call_name_idx, call_site_idx,
        })
    }
}

// ── Thread-local parser ───────────────────────────────────────────────────────

thread_local! {
    static PARSER: RefCell<Parser> = {
        let mut p = Parser::new();
        p.set_language(&tree_sitter_java::language())
            .expect("tree-sitter-java language loaded");
        RefCell::new(p)
    };
}

// ── Public API ────────────────────────────────────────────────────────────────

pub fn extract_file(
    path: &Path,
    source: &[u8],
    queries: &JavaQuerySet,
    interner: &mut Interner,
) -> Result<FileIR, JavaError> {
    let tree = PARSER.with(|cell| {
        let mut parser = cell.borrow_mut();
        parser.parse(source, None).ok_or(JavaError::ParseFailed)
    })?;

    let root = tree.root_node();

    let package  = extract_package(&root, source, queries, interner);
    let imports  = extract_imports(&root, source, queries, interner);
    let (classes, class_refs, method_calls) =
        extract_classes(&root, source, queries, interner, package);

    let path_sym = interner.intern(&path.display().to_string());

    Ok(FileIR {
        id:           FileId::default(),
        path:         path_sym,
        package,
        imports,
        classes,
        fingerprint:  FileFingerprint { size: source.len() as u64, modified: 0, hash: [0u8; 32] },
        class_refs,
        method_calls,
    })
}

// ── Package extraction ────────────────────────────────────────────────────────

fn extract_package(
    root: &Node,
    source: &[u8],
    queries: &JavaQuerySet,
    interner: &mut Interner,
) -> Option<PackageId> {
    let mut cursor = QueryCursor::new();
    for qm in cursor.matches(&queries.packages, *root, source) {
        for cap in qm.captures {
            if cap.index == queries.pkg_name_idx {
                let text = node_text(cap.node, source).ok()?;
                return Some(PackageId(interner.intern(text).0));
            }
        }
    }
    None
}

// ── Import extraction ─────────────────────────────────────────────────────────

fn extract_imports(
    root: &Node,
    source: &[u8],
    queries: &JavaQuerySet,
    interner: &mut Interner,
) -> SmallVec<[SymbolId; 8]> {
    let mut cursor = QueryCursor::new();
    let mut imports = SmallVec::new();

    for qm in cursor.matches(&queries.imports, *root, source) {
        for cap in qm.captures {
            if cap.index == queries.import_decl_idx {
                if let Ok(raw) = node_text(cap.node, source) {
                    let trimmed = raw
                        .trim()
                        .trim_start_matches("import")
                        .trim()
                        .trim_start_matches("static")
                        .trim()
                        .trim_end_matches(';')
                        .trim();
                    if !trimmed.is_empty() {
                        imports.push(interner.intern(trimmed));
                    }
                }
            }
        }
    }
    imports
}

// ── Class extraction ──────────────────────────────────────────────────────────

fn extract_classes(
    root: &Node,
    source: &[u8],
    queries: &JavaQuerySet,
    interner: &mut Interner,
    file_package: Option<PackageId>,
) -> (Vec<ClassIR>, Vec<ClassRef>, Vec<MethodCallSite>) {
    let mut cursor = QueryCursor::new();
    let mut classes: Vec<ClassIR>         = Vec::new();
    let mut all_refs: Vec<ClassRef>        = Vec::new();
    let mut all_calls: Vec<MethodCallSite> = Vec::new();
    let mut class_seq:  u32 = 0;
    // File-global method counter so MethodId is unique within a FileIR.
    let mut method_seq: u32 = 0;

    for qm in cursor.matches(&queries.classes, *root, source) {
        let mut decl_node: Option<Node> = None;
        let mut name_node: Option<Node> = None;

        for cap in qm.captures {
            if cap.index == queries.class_decl_idx {
                decl_node = Some(cap.node);
            } else if cap.index == queries.class_name_idx {
                name_node = Some(cap.node);
            }
        }

        let (Some(decl), Some(name_n)) = (decl_node, name_node) else { continue };

        let name_str = node_text(name_n, source).unwrap_or("");
        let name_sym = interner.intern(name_str);
        let kind     = class_kind_from_node_kind(decl.kind());
        let span     = node_range(&decl);
        let cid      = ClassId(class_seq);
        class_seq   += 1;

        let (methods, calls) =
            extract_methods_for_class(&decl, source, queries, interner, cid, &mut method_seq);
        let refs = extract_class_refs(decl, source, interner, cid);

        all_refs.extend(refs);
        all_calls.extend(calls);

        classes.push(ClassIR {
            id:         cid,
            file:       FileId::default(),
            package:    file_package,
            name:       name_sym,
            kind,
            superclass: None,
            interfaces: SmallVec::new(),
            methods,
            span,
        });
    }

    (classes, all_refs, all_calls)
}

fn class_kind_from_node_kind(kind: &str) -> ClassKind {
    match kind {
        "interface_declaration"        => ClassKind::Interface,
        "enum_declaration"             => ClassKind::Enum,
        "record_declaration"           => ClassKind::Record,
        "annotation_type_declaration"  => ClassKind::Annotation,
        _                              => ClassKind::Class,
    }
}

// ── Inheritance extraction ────────────────────────────────────────────────────

fn extract_class_refs(
    decl: Node,
    source: &[u8],
    interner: &mut Interner,
    class_id: ClassId,
) -> Vec<ClassRef> {
    let mut refs = Vec::new();

    for i in 0..decl.child_count() {
        let child = match decl.child(i) { Some(c) => c, None => continue };
        match child.kind() {
            // class Foo extends Bar
            "superclass" => {
                for j in 0..child.child_count() {
                    if let Some(type_node) = child.child(j) {
                        if let Some(name) = extract_simple_type_name(type_node, source) {
                            refs.push(ClassRef {
                                from_class:  class_id,
                                target_name: interner.intern(name),
                                kind:        ClassRefKind::Extends,
                            });
                        }
                    }
                }
            }
            // class Foo implements Bar, Baz  /  enum Foo implements Bar
            "super_interfaces" => {
                collect_type_list_refs(&child, source, interner, class_id,
                                       ClassRefKind::Implements, &mut refs);
            }
            // interface Foo extends Bar, Baz
            "extends_interfaces" => {
                collect_type_list_refs(&child, source, interner, class_id,
                                       ClassRefKind::Extends, &mut refs);
            }
            _ => {}
        }
    }
    refs
}

fn collect_type_list_refs(
    parent: &Node,
    source: &[u8],
    interner: &mut Interner,
    class_id: ClassId,
    kind: ClassRefKind,
    out: &mut Vec<ClassRef>,
) {
    for i in 0..parent.child_count() {
        let child = match parent.child(i) { Some(c) => c, None => continue };
        if matches!(child.kind(), "type_list" | "interface_type_list") {
            for j in 0..child.named_child_count() {
                if let Some(type_node) = child.named_child(j) {
                    if let Some(name) = extract_simple_type_name(type_node, source) {
                        out.push(ClassRef {
                            from_class:  class_id,
                            target_name: interner.intern(name),
                            kind,
                        });
                    }
                }
            }
        }
    }
}

/// Extract the simple type name from a `type_identifier` or `generic_type` node.
fn extract_simple_type_name<'s>(node: Node, source: &'s [u8]) -> Option<&'s str> {
    match node.kind() {
        "type_identifier" => node_text(node, source).ok(),
        "generic_type" => {
            // generic_type -> type_identifier (first named child)
            for i in 0..node.child_count() {
                if let Some(child) = node.child(i) {
                    if child.kind() == "type_identifier" {
                        return node_text(child, source).ok();
                    }
                }
            }
            None
        }
        _ => None,
    }
}

// ── Method extraction ─────────────────────────────────────────────────────────

fn extract_methods_for_class(
    class_node: &Node,
    source: &[u8],
    queries: &JavaQuerySet,
    interner: &mut Interner,
    class_id: ClassId,
    method_seq: &mut u32,
) -> (Vec<MethodIR>, Vec<MethodCallSite>) {
    let body_kind = body_kind_for_class(class_node.kind());
    let body = match find_child_by_kind(*class_node, body_kind) {
        Some(b) => b,
        None    => return (Vec::new(), Vec::new()),
    };

    let mut cursor  = QueryCursor::new();
    let mut methods: Vec<MethodIR>       = Vec::new();
    let mut calls:   Vec<MethodCallSite> = Vec::new();

    for qm in cursor.matches(&queries.methods, body, source) {
        let mut decl_node: Option<Node> = None;
        let mut name_node: Option<Node> = None;

        for cap in qm.captures {
            if cap.index == queries.method_decl_idx {
                decl_node = Some(cap.node);
            } else if cap.index == queries.method_name_idx {
                name_node = Some(cap.node);
            }
        }

        let (Some(decl), Some(name_n)) = (decl_node, name_node) else { continue };

        // Only direct members of this body (skip inner-class methods).
        if decl.parent().map(|p| p.id()) != Some(body.id()) {
            continue;
        }

        let name_sym = interner.intern(node_text(name_n, source).unwrap_or(""));
        let mid      = MethodId(*method_seq);
        *method_seq += 1;

        let is_constructor = decl.kind() == "constructor_declaration";
        let visibility     = extract_visibility(&decl, source);
        let param_count    = count_parameters(&decl);
        let span           = node_range(&decl);
        let (cyclomatic, cognitive, max_nesting) = compute_complexity(&decl, source, queries);

        let method_calls = extract_calls_for_method(&decl, source, queries, interner, mid);
        calls.extend(method_calls);

        methods.push(MethodIR {
            id:             mid,
            class:          class_id,
            name:           name_sym,
            return_type:    TypeId::default(),
            parameters:     SmallVec::new(),
            metrics:        MethodMetrics {
                line_count:             span.line_count(),
                cyclomatic_complexity:  cyclomatic,
                cognitive_complexity:   cognitive,
                max_nesting_depth:      max_nesting,
                parameter_count:        param_count,
            },
            span,
            is_constructor,
            visibility,
        });
    }

    (methods, calls)
}

// ── Call-site extraction ──────────────────────────────────────────────────────

fn extract_calls_for_method(
    method_node: &Node,
    source: &[u8],
    queries: &JavaQuerySet,
    interner: &mut Interner,
    method_id: MethodId,
) -> Vec<MethodCallSite> {
    let mut cursor = QueryCursor::new();
    let mut sites  = Vec::new();

    for qm in cursor.matches(&queries.calls, *method_node, source) {
        let mut name_node: Option<Node> = None;
        let mut site_node: Option<Node> = None;

        for cap in qm.captures {
            if cap.index == queries.call_name_idx {
                name_node = Some(cap.node);
            } else if cap.index == queries.call_site_idx {
                site_node = Some(cap.node);
            }
        }

        let (Some(name_n), Some(site_n)) = (name_node, site_node) else { continue };

        let callee = interner.intern(node_text(name_n, source).unwrap_or(""));
        sites.push(MethodCallSite {
            from_method: method_id,
            callee_name: callee,
            span:        node_range(&site_n),
        });
    }
    sites
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn body_kind_for_class(class_kind: &str) -> &'static str {
    match class_kind {
        "interface_declaration"       => "interface_body",
        "enum_declaration"            => "enum_body",
        "annotation_type_declaration" => "annotation_type_body",
        _                             => "class_body",
    }
}

fn find_child_by_kind<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    for i in 0..node.child_count() {
        if let Some(child) = node.child(i) {
            if child.kind() == kind {
                return Some(child);
            }
        }
    }
    None
}

fn extract_visibility(decl: &Node, source: &[u8]) -> Visibility {
    let mut cursor = decl.walk();
    for child in decl.children(&mut cursor) {
        if child.kind() == "modifiers" {
            let mut mod_cursor = child.walk();
            for modifier in child.children(&mut mod_cursor) {
                match &source[modifier.byte_range()] {
                    b"public"    => return Visibility::Public,
                    b"private"   => return Visibility::Private,
                    b"protected" => return Visibility::Protected,
                    _            => {}
                }
            }
        }
    }
    Visibility::Package
}

fn count_parameters(decl: &Node) -> u8 {
    let mut cursor = decl.walk();
    for child in decl.children(&mut cursor) {
        if child.kind() == "formal_parameters" {
            let mut count = 0u8;
            let mut pc = child.walk();
            for param in child.named_children(&mut pc) {
                if matches!(param.kind(), "formal_parameter" | "spread_parameter") {
                    count = count.saturating_add(1);
                }
            }
            return count;
        }
    }
    0
}

/// Returns `(cyclomatic, cognitive, max_nesting_depth)` for a method node.
///
/// Note (Phase 1 simplification): `&&`/`||` operators are not counted.
fn compute_complexity(method_node: &Node, source: &[u8], queries: &JavaQuerySet) -> (u32, u32, u8) {
    let mut cursor = QueryCursor::new();
    let mut cyclomatic: u32 = 1;
    let mut cognitive:  u32 = 0;
    let mut max_nesting: u8 = 0;

    for qm in cursor.matches(&queries.complexity, *method_node, source) {
        for cap in qm.captures {
            if cap.index == queries.complexity_node_idx {
                cyclomatic += 1;
                let depth = nesting_depth_in_method(cap.node, method_node);
                if depth > max_nesting { max_nesting = depth; }
                let is_structural = matches!(
                    cap.node.kind(),
                    "if_statement" | "for_statement" | "enhanced_for_statement"
                    | "while_statement" | "do_statement"
                );
                if is_structural { cognitive += 1 + depth as u32; } else { cognitive += 1; }
            }
        }
    }
    (cyclomatic, cognitive, max_nesting)
}

fn nesting_depth_in_method(node: Node, method_node: &Node) -> u8 {
    let structural = [
        "if_statement", "for_statement", "enhanced_for_statement",
        "while_statement", "do_statement",
    ];
    let mut depth: u8 = 0;
    let mut current = node.parent();
    while let Some(parent) = current {
        if parent.id() == method_node.id() { break; }
        if matches!(parent.kind(), "method_declaration" | "constructor_declaration") { break; }
        if structural.contains(&parent.kind()) { depth = depth.saturating_add(1); }
        current = parent.parent();
    }
    depth
}

fn node_text<'s>(node: Node, source: &'s [u8]) -> Result<&'s str, std::str::Utf8Error> {
    std::str::from_utf8(&source[node.byte_range()])
}

fn node_range(node: &Node) -> TextRange {
    TextRange {
        start_byte: node.start_byte() as u32,
        end_byte:   node.end_byte() as u32,
        start_line: node.start_position().row as u32,
        end_line:   node.end_position().row as u32,
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture_path(name: &str) -> PathBuf {
        let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        p.push("../tests/fixtures/java");
        p.push(name);
        p
    }

    fn fixture_bytes(name: &str) -> Vec<u8> {
        std::fs::read(fixture_path(name))
            .unwrap_or_else(|e| panic!("fixture {name}: {e}"))
    }

    fn make_queries() -> JavaQuerySet {
        JavaQuerySet::new(&tree_sitter_java::language()).expect("queries compile")
    }

    // ── Phase 1 tests ────────────────────────────────────────────────────────

    #[test]
    fn test_query_compiles() {
        let lang = tree_sitter_java::language();
        assert!(Query::new(&lang, include_str!("../../queries/java/packages.scm")).is_ok());
        assert!(Query::new(&lang, include_str!("../../queries/java/imports.scm")).is_ok());
        assert!(Query::new(&lang, include_str!("../../queries/java/classes.scm")).is_ok());
        assert!(Query::new(&lang, include_str!("../../queries/java/methods.scm")).is_ok());
        assert!(Query::new(&lang, include_str!("../../queries/java/complexity.scm")).is_ok());
        assert!(Query::new(&lang, include_str!("../../queries/java/calls.scm")).is_ok());
    }

    #[test]
    fn test_simple_class() {
        let source = fixture_bytes("SimpleClass.java");
        let mut interner = Interner::new();
        let ir = extract_file(&fixture_path("SimpleClass.java"), &source, &make_queries(), &mut interner)
            .expect("extracts SimpleClass");
        assert_eq!(ir.classes.len(), 1);
        assert_eq!(interner.resolve_or(ir.classes[0].name, "?"), "SimpleClass");
        assert_eq!(ir.classes[0].methods.len(), 3);
    }

    #[test]
    fn test_complexity_known() {
        let source = fixture_bytes("ComplexMethod.java");
        let mut interner = Interner::new();
        let ir = extract_file(&fixture_path("ComplexMethod.java"), &source, &make_queries(), &mut interner)
            .expect("extracts ComplexMethod");
        let method = ir.classes[0].methods.iter()
            .find(|m| interner.resolve_or(m.name, "") == "method18")
            .expect("method18 found");
        assert_eq!(method.metrics.cyclomatic_complexity, 18);
    }

    #[test]
    fn test_nested_classes() {
        let source = fixture_bytes("NestedClasses.java");
        let mut interner = Interner::new();
        let ir = extract_file(&fixture_path("NestedClasses.java"), &source, &make_queries(), &mut interner)
            .expect("extracts NestedClasses");
        assert!(ir.classes.len() >= 2);
    }

    #[test]
    fn test_generics_no_panic() {
        let source = fixture_bytes("Generics.java");
        let mut interner = Interner::new();
        let result = extract_file(&fixture_path("Generics.java"), &source, &make_queries(), &mut interner);
        assert!(result.is_ok());
    }

    #[test]
    fn test_malformed_no_panic() {
        let source = fixture_bytes("MalformedPartial.java");
        let mut interner = Interner::new();
        let _ = extract_file(&fixture_path("MalformedPartial.java"), &source, &make_queries(), &mut interner);
    }

    #[test]
    fn test_enum_extraction() {
        let source = fixture_bytes("Enums.java");
        let mut interner = Interner::new();
        let ir = extract_file(&fixture_path("Enums.java"), &source, &make_queries(), &mut interner)
            .expect("extracts Enums");
        assert!(ir.classes.iter().any(|c| c.kind == ClassKind::Enum));
    }

    #[test]
    fn test_record_extraction() {
        let source = fixture_bytes("Records.java");
        let mut interner = Interner::new();
        let ir = extract_file(&fixture_path("Records.java"), &source, &make_queries(), &mut interner)
            .expect("extracts Records");
        assert!(ir.classes.iter().any(|c| c.kind == ClassKind::Record));
    }

    // ── Phase 3 tests ────────────────────────────────────────────────────────

    #[test]
    fn test_inheritance_extracted() {
        let source = fixture_bytes("Dog.java");
        let mut interner = Interner::new();
        let ir = extract_file(&fixture_path("Dog.java"), &source, &make_queries(), &mut interner)
            .expect("extracts Dog");
        let extends = ir.class_refs.iter()
            .find(|r| r.kind == ClassRefKind::Extends)
            .expect("Dog should have an Extends ref");
        assert_eq!(interner.resolve_or(extends.target_name, "?"), "Animal");
    }

    #[test]
    fn test_interface_extracted() {
        let source = fixture_bytes("Bird.java");
        let mut interner = Interner::new();
        let ir = extract_file(&fixture_path("Bird.java"), &source, &make_queries(), &mut interner)
            .expect("extracts Bird");
        let names: Vec<&str> = ir.class_refs.iter()
            .map(|r| interner.resolve_or(r.target_name, "?"))
            .collect();
        assert!(names.contains(&"Animal"),  "Bird extends Animal");
        assert!(names.contains(&"Flyable"), "Bird implements Flyable");
    }

    #[test]
    fn test_method_calls_extracted() {
        let source = fixture_bytes("CrossFileCall.java");
        let mut interner = Interner::new();
        let ir = extract_file(&fixture_path("CrossFileCall.java"), &source, &make_queries(), &mut interner)
            .expect("extracts CrossFileCall");
        assert!(!ir.method_calls.is_empty(), "should have at least one call site");
        let call_names: Vec<&str> = ir.method_calls.iter()
            .map(|c| interner.resolve_or(c.callee_name, "?"))
            .collect();
        assert!(call_names.iter().any(|n| *n == "makeSound"),
            "CrossFileCall.java should call makeSound; got: {call_names:?}");
    }

    #[test]
    fn test_external_import_no_panic() {
        let source = fixture_bytes("ExternalImport.java");
        let mut interner = Interner::new();
        let result = extract_file(&fixture_path("ExternalImport.java"), &source, &make_queries(), &mut interner);
        assert!(result.is_ok(), "external imports must not panic: {result:?}");
    }

    #[test]
    fn test_method_ids_unique_per_file() {
        // MethodId must be file-globally unique so storage can map them to DB rowids.
        let source = fixture_bytes("NestedClasses.java");
        let mut interner = Interner::new();
        let ir = extract_file(&fixture_path("NestedClasses.java"), &source, &make_queries(), &mut interner)
            .expect("extracts NestedClasses");
        let mut ids: Vec<u32> = ir.classes.iter()
            .flat_map(|c| c.methods.iter().map(|m| m.id.0))
            .collect();
        let before = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), before, "MethodIds must be unique within a FileIR");
    }
}
