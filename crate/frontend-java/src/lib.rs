use std::cell::RefCell;
use std::path::Path;

use ra_core::{ClassId, FileFingerprint, FileId, Interner, MethodId, PackageId, SymbolId, TypeId};
use ra_ir::{
    ClassIR, ClassKind, FileIR, MethodIR, MethodMetrics, TextRange, Visibility,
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
    #[error("UTF-8 error in source: {0}")]
    Utf8(#[from] std::str::Utf8Error),
}

// ── Query set ────────────────────────────────────────────────────────────────

/// All tree-sitter queries compiled once from the `.scm` files.
///
/// Construct via `JavaQuerySet::new(&language)` at process startup.
/// Thread-safe: share as `Arc<JavaQuerySet>` across rayon workers.
pub struct JavaQuerySet {
    pub packages:   Query,
    pub imports:    Query,
    pub classes:    Query,
    pub methods:    Query,
    pub complexity: Query,
    // Capture index caches
    pkg_name_idx:   u32,
    import_decl_idx: u32,
    class_decl_idx:  u32,
    class_name_idx:  u32,
    method_decl_idx: u32,
    method_name_idx: u32,
    complexity_node_idx: u32,
}

impl JavaQuerySet {
    pub fn new(lang: &Language) -> Result<Self, JavaError> {
        let packages   = Query::new(lang, include_str!("../../queries/java/packages.scm"))?;
        let imports    = Query::new(lang, include_str!("../../queries/java/imports.scm"))?;
        let classes    = Query::new(lang, include_str!("../../queries/java/classes.scm"))?;
        let methods    = Query::new(lang, include_str!("../../queries/java/methods.scm"))?;
        let complexity = Query::new(lang, include_str!("../../queries/java/complexity.scm"))?;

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

        Ok(Self {
            packages, imports, classes, methods, complexity,
            pkg_name_idx, import_decl_idx,
            class_decl_idx, class_name_idx,
            method_decl_idx, method_name_idx,
            complexity_node_idx,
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

/// Extract a [`FileIR`] from raw Java source bytes.
///
/// Uses a thread-local [`Parser`], so this function is safe to call from
/// multiple rayon threads simultaneously.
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
    let classes  = extract_classes(&root, source, queries, interner, package);

    let path_sym = interner.intern(&path.display().to_string());

    Ok(FileIR {
        id:          FileId::default(), // assigned by storage in Phase 2
        path:        path_sym,
        package,
        imports,
        classes,
        fingerprint: FileFingerprint {
            size:     source.len() as u64,
            modified: 0,
            hash:     [0u8; 32],
        },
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
                // Strip leading "import " and trailing ";" and whitespace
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
) -> Vec<ClassIR> {
    let mut cursor = QueryCursor::new();
    let mut classes: Vec<ClassIR> = Vec::new();
    let mut class_seq: u32 = 0;

    // Each QueryMatch has both @class.decl and @class.name captures.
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

        let name_str  = node_text(name_n, source).unwrap_or("");
        let name_sym  = interner.intern(name_str);
        let kind      = class_kind_from_node_kind(decl.kind());
        let span      = node_range(&decl);
        let cid       = ClassId(class_seq);
        class_seq    += 1;

        let methods = extract_methods_for_class(&decl, source, queries, interner, cid);

        classes.push(ClassIR {
            id:         cid,
            file:       FileId::default(),
            package:    file_package,
            name:       name_sym,
            kind,
            superclass: None,   // Phase 3
            interfaces: SmallVec::new(), // Phase 3
            methods,
            span,
        });
    }

    classes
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

// ── Method extraction ─────────────────────────────────────────────────────────

fn extract_methods_for_class(
    class_node: &Node,
    source: &[u8],
    queries: &JavaQuerySet,
    interner: &mut Interner,
    class_id: ClassId,
) -> Vec<MethodIR> {
    // Find the class body node — the direct child that contains member declarations.
    let body_kind = body_kind_for_class(class_node.kind());
    let body = match find_child_by_kind(*class_node, body_kind) {
        Some(b) => b,
        None => return Vec::new(),
    };

    let mut cursor = QueryCursor::new();
    let mut methods: Vec<MethodIR> = Vec::new();
    let mut method_seq: u32 = 0;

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

        // Skip methods that are NOT direct members of this body.
        // If the method's parent is not `body`, it belongs to an inner class.
        if decl.parent().map(|p| p.id()) != Some(body.id()) {
            continue;
        }

        let name_str = node_text(name_n, source).unwrap_or("");
        let name_sym = interner.intern(name_str);

        let is_constructor = decl.kind() == "constructor_declaration";
        let visibility     = extract_visibility(&decl, source);
        let param_count    = count_parameters(&decl);
        let span           = node_range(&decl);
        let line_count     = span.line_count();

        let (cyclomatic, cognitive, max_nesting) =
            compute_complexity(&decl, source, queries);

        methods.push(MethodIR {
            id: MethodId(method_seq),
            class: class_id,
            name: name_sym,
            return_type: TypeId::default(), // Phase 3
            parameters: SmallVec::new(),    // Phase 3
            metrics: MethodMetrics {
                line_count,
                cyclomatic_complexity: cyclomatic,
                cognitive_complexity:  cognitive,
                max_nesting_depth:     max_nesting,
                parameter_count:       param_count,
            },
            span,
            is_constructor,
            visibility,
        });
        method_seq += 1;
    }

    methods
}

fn body_kind_for_class(class_kind: &str) -> &'static str {
    match class_kind {
        "interface_declaration"       => "interface_body",
        "enum_declaration"            => "enum_body",
        "annotation_type_declaration" => "annotation_type_body",
        _                             => "class_body",
    }
}

fn find_child_by_kind<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    // Avoid cursor borrow — child(i) returns Node<'a> without tying lifetime to a cursor.
    for i in 0..node.child_count() {
        if let Some(child) = node.child(i) {
            if child.kind() == kind {
                return Some(child);
            }
        }
    }
    None
}

// ── Visibility ────────────────────────────────────────────────────────────────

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

// ── Parameter counting ────────────────────────────────────────────────────────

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

// ── Complexity ────────────────────────────────────────────────────────────────

/// Returns `(cyclomatic, cognitive, max_nesting_depth)` for a method node.
///
/// Cyclomatic = count of all `@complexity.node` captures + 1 (base).
/// Cognitive  = sum of (1 + nesting_depth) for structural nodes,
///              flat +1 for catch/switch_label/conditional_expression.
///
/// Note (Phase 1 simplification): `&&`/`||` operators are not counted.
/// Note: complexity of nested anonymous classes/lambdas contributes to the
/// outer method — this is an over-approximation for rare cases.
fn compute_complexity(
    method_node: &Node,
    source: &[u8],
    queries: &JavaQuerySet,
) -> (u32, u32, u8) {
    let mut cursor = QueryCursor::new();
    let mut cyclomatic: u32 = 1; // base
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
                    "if_statement"
                    | "for_statement"
                    | "enhanced_for_statement"
                    | "while_statement"
                    | "do_statement"
                );
                if is_structural {
                    cognitive += 1 + depth as u32;
                } else {
                    cognitive += 1;
                }
            }
        }
    }

    (cyclomatic, cognitive, max_nesting)
}

/// Walk parent chain counting structural nesting nodes, stopping at the method.
fn nesting_depth_in_method(node: Node, method_node: &Node) -> u8 {
    let structural = [
        "if_statement",
        "for_statement",
        "enhanced_for_statement",
        "while_statement",
        "do_statement",
    ];
    let mut depth: u8 = 0;
    let mut current = node.parent();
    while let Some(parent) = current {
        if parent.id() == method_node.id() {
            break;
        }
        if matches!(parent.kind(), "method_declaration" | "constructor_declaration") {
            break;
        }
        if structural.contains(&parent.kind()) {
            depth = depth.saturating_add(1);
        }
        current = parent.parent();
    }
    depth
}

// ── Helpers ───────────────────────────────────────────────────────────────────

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
        JavaQuerySet::new(&tree_sitter_java::language())
            .expect("queries compile")
    }

    #[test]
    fn test_query_compiles() {
        let lang = tree_sitter_java::language();
        assert!(Query::new(&lang, include_str!("../../queries/java/packages.scm")).is_ok());
        assert!(Query::new(&lang, include_str!("../../queries/java/imports.scm")).is_ok());
        assert!(Query::new(&lang, include_str!("../../queries/java/classes.scm")).is_ok());
        assert!(Query::new(&lang, include_str!("../../queries/java/methods.scm")).is_ok());
        assert!(Query::new(&lang, include_str!("../../queries/java/complexity.scm")).is_ok());
    }

    #[test]
    fn test_simple_class() {
        let source = fixture_bytes("SimpleClass.java");
        let queries = make_queries();
        let mut interner = Interner::new();
        let ir = extract_file(&fixture_path("SimpleClass.java"), &source, &queries, &mut interner)
            .expect("extracts SimpleClass");
        assert_eq!(ir.classes.len(), 1);
        let cls = &ir.classes[0];
        assert_eq!(interner.resolve_or(cls.name, "?"), "SimpleClass");
        assert_eq!(cls.kind, ClassKind::Class);
        // constructor + getName + setName = 3
        assert_eq!(cls.methods.len(), 3);
    }

    #[test]
    fn test_complexity_known() {
        let source = fixture_bytes("ComplexMethod.java");
        let queries = make_queries();
        let mut interner = Interner::new();
        let ir = extract_file(&fixture_path("ComplexMethod.java"), &source, &queries, &mut interner)
            .expect("extracts ComplexMethod");
        let method = ir.classes[0].methods.iter()
            .find(|m| interner.resolve_or(m.name, "") == "method18")
            .expect("method18 found");
        assert_eq!(method.metrics.cyclomatic_complexity, 18,
            "cyclomatic should be 18 (17 ifs + 1 base)");
    }

    #[test]
    fn test_nested_classes() {
        let source = fixture_bytes("NestedClasses.java");
        let queries = make_queries();
        let mut interner = Interner::new();
        let ir = extract_file(&fixture_path("NestedClasses.java"), &source, &queries, &mut interner)
            .expect("extracts NestedClasses");
        // Outer + at least one inner class
        assert!(ir.classes.len() >= 2, "expected outer + inner class");
    }

    #[test]
    fn test_generics_no_panic() {
        let source = fixture_bytes("Generics.java");
        let queries = make_queries();
        let mut interner = Interner::new();
        let result = extract_file(&fixture_path("Generics.java"), &source, &queries, &mut interner);
        assert!(result.is_ok(), "generics must not panic: {result:?}");
    }

    #[test]
    fn test_malformed_no_panic() {
        let source = fixture_bytes("MalformedPartial.java");
        let queries = make_queries();
        let mut interner = Interner::new();
        // tree-sitter is error-tolerant; parse succeeds even on broken code
        let _result = extract_file(&fixture_path("MalformedPartial.java"), &source, &queries, &mut interner);
        // whether Ok or Err, the process must not panic
    }

    #[test]
    fn test_enum_extraction() {
        let source = fixture_bytes("Enums.java");
        let queries = make_queries();
        let mut interner = Interner::new();
        let ir = extract_file(&fixture_path("Enums.java"), &source, &queries, &mut interner)
            .expect("extracts Enums");
        let enm = ir.classes.iter().find(|c| c.kind == ClassKind::Enum);
        assert!(enm.is_some(), "at least one enum class");
    }

    #[test]
    fn test_record_extraction() {
        let source = fixture_bytes("Records.java");
        let queries = make_queries();
        let mut interner = Interner::new();
        let ir = extract_file(&fixture_path("Records.java"), &source, &queries, &mut interner)
            .expect("extracts Records");
        let rec = ir.classes.iter().find(|c| c.kind == ClassKind::Record);
        assert!(rec.is_some(), "at least one record class");
    }
}
