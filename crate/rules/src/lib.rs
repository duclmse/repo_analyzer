use std::path::{Path, PathBuf};

use frontend_java::PatternQuery;
use serde::Deserialize;
use storage::{
    query_forbidden_imports, query_layer_violations, query_methods_by_metric, Repository,
};

// ── Errors ────────────────────────────────────────────────────────────────────

#[derive(Debug, thiserror::Error)]
pub enum RulesError {
    #[error("I/O error reading rules from {0}: {1}")]
    Io(String, #[source] std::io::Error),
    #[error("YAML parse error in {0}: {1}")]
    YamlParse(String, String),
    #[error("query compile error in rule '{0}': {1}")]
    QueryCompile(String, String),
    #[error("invalid metric '{0}'")]
    InvalidMetric(String),
    #[error("invalid operator '{0}'")]
    InvalidOperator(String),
    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),
}

// ── Rule types ────────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct RuleSpec {
    id:       String,
    #[serde(rename = "type")]
    kind:     String,
    // metric rule fields
    metric:   Option<String>,
    operator: Option<String>,
    value:    Option<i64>,
    // ast_pattern rule fields
    query:    Option<String>,
    capture:  Option<String>,
    language: Option<String>,
    // semantic rule fields
    #[serde(rename = "kind")]
    sem_kind: Option<String>,
    pattern:  Option<String>,
    from_package_pattern: Option<String>,
    to_package_pattern:   Option<String>,
    // common
    severity: String,
    message:  String,
}

/// A metric threshold rule evaluated entirely from the DB.
#[derive(Debug)]
pub struct MetricRule {
    pub id:       String,
    pub metric:   String,
    pub operator: String,
    pub value:    i64,
    pub severity: String,
    pub message:  String,
    /// Validated DB column name (mapped from `metric`).
    db_col: &'static str,
    /// SQL operator string.
    op_str: &'static str,
}

/// An AST pattern rule backed by a compiled tree-sitter query.
pub struct AstPatternRule {
    pub id:       String,
    pub severity: String,
    pub message:  String,
    compiled:     PatternQuery,
}

/// A semantic rule evaluated from stored relationship data in the DB.
#[derive(Debug)]
pub struct SemanticRule {
    pub id:       String,
    pub sem_kind: SemanticKind,
    pub severity: String,
    pub message:  String,
}

#[derive(Debug)]
pub enum SemanticKind {
    ForbiddenImport { pattern: String },
    LayerViolation  { from_pkg: String, to_pkg: String },
}

/// All rules loaded from a directory.
#[derive(Default)]
pub struct RuleSet {
    pub metric:   Vec<MetricRule>,
    pub pattern:  Vec<AstPatternRule>,
    pub semantic: Vec<SemanticRule>,
}

// ── Rule loading ──────────────────────────────────────────────────────────────

/// Load all `.yaml` / `.yml` files from `dir` into a `RuleSet`.
/// Compiles tree-sitter queries for `ast_pattern` rules at load time.
/// Fails fast if any query is invalid.
pub fn load_rules(dir: &Path) -> Result<RuleSet, RulesError> {
    let mut set = RuleSet::default();

    let read_dir = std::fs::read_dir(dir).map_err(|e| {
        RulesError::Io(dir.display().to_string(), e)
    })?;

    for entry in read_dir {
        let entry = entry.map_err(|e| RulesError::Io(dir.display().to_string(), e))?;
        let path  = entry.path();
        let ext   = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext != "yaml" && ext != "yml" {
            continue;
        }

        let content = std::fs::read_to_string(&path)
            .map_err(|e| RulesError::Io(path.display().to_string(), e))?;

        let spec: RuleSpec = serde_yaml::from_str(&content)
            .map_err(|e| RulesError::YamlParse(path.display().to_string(), e.to_string()))?;

        match spec.kind.as_str() {
            "metric" => {
                let metric   = spec.metric.unwrap_or_default();
                let operator = spec.operator.unwrap_or_default();
                let db_col   = metric_to_db_col(&metric)?;
                let op_str   = validate_operator(&operator)?;
                set.metric.push(MetricRule {
                    id: spec.id,
                    metric,
                    operator,
                    value: spec.value.unwrap_or(0),
                    severity: spec.severity,
                    message: spec.message,
                    db_col,
                    op_str,
                });
            }
            "ast_pattern" => {
                let query_str   = spec.query.unwrap_or_default();
                let capture_str = spec.capture.unwrap_or_default();
                let _ = spec.language; // reserved; only Java supported for now
                let compiled = PatternQuery::compile(&query_str, &capture_str)
                    .map_err(|e| RulesError::QueryCompile(spec.id.clone(), e.to_string()))?;
                set.pattern.push(AstPatternRule {
                    id:       spec.id,
                    severity: spec.severity,
                    message:  spec.message,
                    compiled,
                });
            }
            "semantic" => {
                let sem_kind_str = spec.sem_kind.unwrap_or_default();
                let sem_kind = match sem_kind_str.as_str() {
                    "forbidden_import" => {
                        let raw = spec.pattern.unwrap_or_default();
                        let sql_pat = glob_to_sql_like(&raw);
                        SemanticKind::ForbiddenImport { pattern: sql_pat }
                    }
                    "layer_violation" => {
                        let from = glob_to_sql_like(
                            &spec.from_package_pattern.unwrap_or_default()
                        );
                        let to = glob_to_sql_like(
                            &spec.to_package_pattern.unwrap_or_default()
                        );
                        SemanticKind::LayerViolation { from_pkg: from, to_pkg: to }
                    }
                    other => {
                        return Err(RulesError::YamlParse(
                            path.display().to_string(),
                            format!("unknown semantic kind '{other}'"),
                        ));
                    }
                };
                set.semantic.push(SemanticRule {
                    id:       spec.id,
                    sem_kind,
                    severity: spec.severity,
                    message:  spec.message,
                });
            }
            other => {
                return Err(RulesError::YamlParse(
                    path.display().to_string(),
                    format!("unknown rule type '{other}'"),
                ));
            }
        }
    }

    Ok(set)
}

// ── Diagnostic type ───────────────────────────────────────────────────────────

/// A single violation produced by rule evaluation.
#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub file_id:    i64,
    pub file_path:  String,
    pub rule_id:    String,
    pub severity:   String,
    pub start_line: u32,
    pub end_line:   u32,
    pub start_byte: u32,
    pub end_byte:   u32,
    pub message:    String,
}

// ── Evaluation ────────────────────────────────────────────────────────────────

/// Evaluate all metric rules against the DB. No file I/O required.
pub fn eval_metric_rules(
    rules: &[MetricRule],
    repo: &Repository,
) -> Result<Vec<Diagnostic>, RulesError> {
    let mut diags = Vec::new();
    for rule in rules {
        let rows = query_methods_by_metric(repo, rule.db_col, rule.op_str, rule.value)?;
        for row in rows {
            let message = rule.message
                .replace("{method}", &row.method_name)
                .replace("{class}",  &row.class_name)
                .replace("{value}",  &row.metric_value.to_string());
            diags.push(Diagnostic {
                file_id:    row.file_id,
                file_path:  row.file_path,
                rule_id:    rule.id.clone(),
                severity:   rule.severity.clone(),
                start_line: row.start_line,
                end_line:   row.end_line,
                start_byte: 0,
                end_byte:   0,
                message,
            });
        }
    }
    Ok(diags)
}

/// Evaluate all AST pattern rules by re-parsing source files.
/// Only called when at least one `ast_pattern` rule is active.
pub fn eval_pattern_rules(
    rules: &[AstPatternRule],
    files: &[(i64, PathBuf)],
) -> Result<Vec<Diagnostic>, RulesError> {
    let mut diags = Vec::new();
    for (file_id, path) in files {
        let source = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("warn: could not read {}: {e}", path.display());
                continue;
            }
        };
        for rule in rules {
            let matches = rule.compiled.eval(&source).map_err(|e| {
                RulesError::QueryCompile(rule.id.clone(), e.to_string())
            })?;
            for m in matches {
                diags.push(Diagnostic {
                    file_id:    *file_id,
                    file_path:  path.display().to_string(),
                    rule_id:    rule.id.clone(),
                    severity:   rule.severity.clone(),
                    start_line: m.start_line,
                    end_line:   m.end_line,
                    start_byte: m.start_byte,
                    end_byte:   m.end_byte,
                    message:    rule.message.clone(),
                });
            }
        }
    }
    Ok(diags)
}

/// Evaluate all semantic rules from stored DB data. No file I/O required.
pub fn eval_semantic_rules(
    rules: &[SemanticRule],
    repo: &Repository,
) -> Result<Vec<Diagnostic>, RulesError> {
    let mut diags = Vec::new();
    for rule in rules {
        match &rule.sem_kind {
            SemanticKind::ForbiddenImport { pattern } => {
                let rows = query_forbidden_imports(repo, pattern)?;
                for row in rows {
                    let message = rule.message
                        .replace("{pattern}", pattern)
                        .replace("{import}", &row.import_name);
                    diags.push(Diagnostic {
                        file_id:    row.file_id,
                        file_path:  row.file_path,
                        rule_id:    rule.id.clone(),
                        severity:   rule.severity.clone(),
                        start_line: 0,
                        end_line:   0,
                        start_byte: 0,
                        end_byte:   0,
                        message,
                    });
                }
            }
            SemanticKind::LayerViolation { from_pkg, to_pkg } => {
                let rows = query_layer_violations(repo, from_pkg, to_pkg)?;
                for row in rows {
                    let message = rule.message
                        .replace("{from}", &row.file_path)
                        .replace("{to}",   &row.dep_file_path);
                    diags.push(Diagnostic {
                        file_id:    row.file_id,
                        file_path:  row.file_path,
                        rule_id:    rule.id.clone(),
                        severity:   rule.severity.clone(),
                        start_line: 0,
                        end_line:   0,
                        start_byte: 0,
                        end_byte:   0,
                        message,
                    });
                }
            }
        }
    }
    Ok(diags)
}

// ── SARIF 2.1 serialization ───────────────────────────────────────────────────

use serde::Serialize;
use storage::DiagnosticWithPath;

#[derive(Serialize)]
pub struct SarifLog {
    #[serde(rename = "$schema")]
    pub schema:  &'static str,
    pub version: &'static str,
    pub runs:    Vec<SarifRun>,
}

#[derive(Serialize)]
pub struct SarifRun {
    pub tool:    SarifTool,
    pub results: Vec<SarifResult>,
}

#[derive(Serialize)]
pub struct SarifTool {
    pub driver: SarifDriver,
}

#[derive(Serialize)]
pub struct SarifDriver {
    pub name:    &'static str,
    pub version: &'static str,
    pub rules:   Vec<SarifRuleDef>,
}

#[derive(Serialize)]
pub struct SarifRuleDef {
    pub id:               String,
    #[serde(rename = "shortDescription")]
    pub short_description: SarifMessage,
}

#[derive(Serialize)]
pub struct SarifResult {
    #[serde(rename = "ruleId")]
    pub rule_id:   String,
    pub level:     String,
    pub message:   SarifMessage,
    pub locations: Vec<SarifLocation>,
}

#[derive(Serialize)]
pub struct SarifLocation {
    #[serde(rename = "physicalLocation")]
    pub physical_location: SarifPhysicalLocation,
}

#[derive(Serialize)]
pub struct SarifPhysicalLocation {
    #[serde(rename = "artifactLocation")]
    pub artifact_location: SarifArtifactLocation,
    pub region:            SarifRegion,
}

#[derive(Serialize)]
pub struct SarifArtifactLocation {
    pub uri: String,
}

#[derive(Serialize)]
pub struct SarifRegion {
    #[serde(rename = "startLine")]
    pub start_line: u32,
    #[serde(rename = "endLine")]
    pub end_line:   u32,
}

#[derive(Serialize)]
pub struct SarifMessage {
    pub text: String,
}

/// Build a SARIF log from persisted diagnostics.
pub fn build_sarif(diags: &[DiagnosticWithPath]) -> SarifLog {
    // Collect unique rule IDs for the driver rules list.
    let mut rule_ids: Vec<String> = diags.iter().map(|d| d.rule_id.clone()).collect();
    rule_ids.sort();
    rule_ids.dedup();

    let sarif_rules: Vec<SarifRuleDef> = rule_ids
        .iter()
        .map(|id| SarifRuleDef {
            id: id.clone(),
            short_description: SarifMessage { text: id.clone() },
        })
        .collect();

    let results: Vec<SarifResult> = diags
        .iter()
        .map(|d| SarifResult {
            rule_id: d.rule_id.clone(),
            level:   severity_to_sarif_level(&d.severity),
            message: SarifMessage { text: d.message.clone() },
            locations: vec![SarifLocation {
                physical_location: SarifPhysicalLocation {
                    artifact_location: SarifArtifactLocation {
                        uri: path_to_uri(&d.file_path),
                    },
                    region: SarifRegion {
                        start_line: d.start_line.max(1),
                        end_line:   d.end_line.max(1),
                    },
                },
            }],
        })
        .collect();

    SarifLog {
        schema:  "https://schemastore.azurewebsites.net/schemas/json/sarif-2.1.0.json",
        version: "2.1.0",
        runs: vec![SarifRun {
            tool: SarifTool {
                driver: SarifDriver {
                    name:    "repo-analyzer",
                    version: "0.1.0",
                    rules:   sarif_rules,
                },
            },
            results,
        }],
    }
}

// ── Internal helpers ──────────────────────────────────────────────────────────

fn metric_to_db_col(metric: &str) -> Result<&'static str, RulesError> {
    match metric {
        "cyclomatic_complexity" => Ok("complexity"),
        "cognitive_complexity"  => Ok("cognitive_complexity"),
        "line_count"            => Ok("line_count"),
        "param_count"           => Ok("param_count"),
        "max_nesting"           => Ok("max_nesting"),
        other                   => Err(RulesError::InvalidMetric(other.to_owned())),
    }
}

fn validate_operator(op: &str) -> Result<&'static str, RulesError> {
    match op {
        ">"  => Ok(">"),
        ">=" => Ok(">="),
        "<"  => Ok("<"),
        "<=" => Ok("<="),
        "==" => Ok("="),
        "!=" => Ok("!="),
        other => Err(RulesError::InvalidOperator(other.to_owned())),
    }
}

/// Convert a glob pattern (`*` wildcard, `.` literal) to SQL LIKE (`%` wildcard).
/// Escapes pre-existing `%` and `_` characters using backslash so they are treated
/// as literals. Callers must pair this with `ESCAPE '\'` in their SQL.
fn glob_to_sql_like(pat: &str) -> String {
    pat.replace('%', r"\%")
       .replace('_', r"\_")
       .replace('*', "%")
}

fn severity_to_sarif_level(sev: &str) -> String {
    match sev {
        "error"   => "error".to_owned(),
        "warning" => "warning".to_owned(),
        _         => "note".to_owned(),
    }
}

fn path_to_uri(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    if normalized.starts_with('/') {
        format!("file://{normalized}")
    } else {
        format!("file:///{normalized}")
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture_path(name: &str) -> PathBuf {
        let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        // crate/rules → crate/tests/fixtures
        p.push("../../crate/tests/fixtures");
        p.push(name);
        p
    }

    /// Open a temp-file repo and insert one method with known metrics.
    fn repo_with_complex_method() -> (tempfile::TempDir, storage::Repository) {
        let dir  = tempfile::tempdir().expect("tmpdir");
        let path = dir.path().join("index.db");
        let repo = storage::open(&path).expect("open");
        repo.conn.execute_batch(
            "INSERT INTO files (path, hash, size, modified)
             VALUES ('Foo.java', X'00', 100, 1000);
             INSERT INTO packages (name) VALUES ('com.example');
             INSERT INTO classes (file_id, package_id, class_name, kind, start_line, end_line)
             VALUES (1, 1, 'Foo', 'class', 1, 50);
             INSERT INTO methods (class_id, method_name, return_type, start_line, end_line,
                                  line_count, complexity, cognitive_complexity, max_nesting,
                                  param_count, visibility)
             VALUES (1, 'complexMethod', 'void', 5, 40, 35, 20, 18, 4, 3, 'public');",
        )
        .expect("seed data");
        (dir, repo)
    }

    #[test]
    fn test_metric_rule_fires() {
        let (_dir, repo) = repo_with_complex_method();

        let rules = vec![MetricRule {
            id:       "too-complex".into(),
            metric:   "cyclomatic_complexity".into(),
            operator: ">".into(),
            value:    15,
            severity: "error".into(),
            message:  "Method '{method}' complexity={value}".into(),
            db_col:   "complexity",
            op_str:   ">",
        }];

        let diags = eval_metric_rules(&rules, &repo).expect("eval");
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].rule_id, "too-complex");
        assert!(diags[0].message.contains("complexMethod"));
        assert!(diags[0].message.contains("20"));
    }

    #[test]
    fn test_metric_rule_clean() {
        let (_dir, repo) = repo_with_complex_method();

        let rules = vec![MetricRule {
            id:       "too-complex".into(),
            metric:   "cyclomatic_complexity".into(),
            operator: ">".into(),
            value:    50,
            severity: "error".into(),
            message:  "complexity={value}".into(),
            db_col:   "complexity",
            op_str:   ">",
        }];

        let diags = eval_metric_rules(&rules, &repo).expect("eval");
        assert!(diags.is_empty(), "no violations expected");
    }

    #[test]
    fn test_pattern_rule_fires() {
        let path   = fixture_path("java/EmptyCatch.java");
        assert!(path.exists(), "fixture missing: {}", path.display());
        let source = std::fs::read(&path).expect("read fixture");

        // Match catch blocks whose body block contains only { and } (empty body).
        let compiled = PatternQuery::compile(
            "(catch_clause (block \"{\" . \"}\") @empty.catch)",
            "empty.catch",
        )
        .expect("compile empty-catch pattern");

        let matches = compiled.eval(&source).expect("eval");
        // EmptyCatch.java has 2 catch blocks (comments are not AST nodes)
        assert!(
            matches.len() >= 1,
            "expected ≥1 empty-catch match, got {}",
            matches.len()
        );
    }

    #[test]
    fn test_forbidden_import_fires() {
        let dir  = tempfile::tempdir().expect("tmpdir");
        let path = dir.path().join("index.db");
        let repo = storage::open(&path).expect("open");
        repo.conn.execute_batch(
            "INSERT INTO files (path, hash, size, modified)
             VALUES ('ForbiddenImport.java', X'00', 100, 1000);
             INSERT INTO imports (file_id, import_name)
             VALUES (1, 'sun.misc.Unsafe');",
        )
        .expect("seed");

        let rules = vec![SemanticRule {
            id:       "no-sun".into(),
            sem_kind: SemanticKind::ForbiddenImport { pattern: "sun.%".into() },
            severity: "error".into(),
            message:  "Forbidden import: {import}".into(),
        }];

        let diags = eval_semantic_rules(&rules, &repo).expect("eval");
        assert_eq!(diags.len(), 1);
        assert!(diags[0].message.contains("sun.misc.Unsafe"));
    }

    #[test]
    fn test_rule_load_invalid_query_fails_fast() {
        let dir       = tempfile::tempdir().expect("tmpdir");
        let rule_file = dir.path().join("bad.yaml");
        std::fs::write(
            &rule_file,
            "id: bad\ntype: ast_pattern\nlanguage: java\n\
             query: \"(NOT VALID QUERY\"\ncapture: x\n\
             severity: error\nmessage: bad\n",
        )
        .expect("write");

        assert!(
            load_rules(dir.path()).is_err(),
            "invalid query must cause load_rules to fail"
        );
    }

    #[test]
    fn test_message_template_substitution() {
        let (_dir, repo) = repo_with_complex_method();

        let rules = vec![MetricRule {
            id:       "cx".into(),
            metric:   "cyclomatic_complexity".into(),
            operator: ">".into(),
            value:    10,
            severity: "error".into(),
            message:  "Class {class} method {method} has value {value}".into(),
            db_col:   "complexity",
            op_str:   ">",
        }];

        let diags = eval_metric_rules(&rules, &repo).expect("eval");
        assert_eq!(diags.len(), 1);
        assert!(diags[0].message.contains("Foo"),           "class substituted");
        assert!(diags[0].message.contains("complexMethod"), "method substituted");
        assert!(diags[0].message.contains("20"),            "value substituted");
    }

    #[test]
    fn test_layer_violation_fires() {
        let dir  = tempfile::tempdir().expect("tmpdir");
        let path = dir.path().join("index.db");
        let repo = storage::open(&path).expect("open");
        repo.conn.execute_batch(
            "INSERT INTO files (path, hash, size, modified)
             VALUES ('controller/UserController.java', X'00', 100, 1000);
             INSERT INTO files (path, hash, size, modified)
             VALUES ('repository/UserRepository.java', X'00', 100, 1000);
             INSERT INTO packages (name) VALUES ('com.example.controller');
             INSERT INTO packages (name) VALUES ('com.example.repository');
             INSERT INTO classes (file_id, package_id, class_name, kind, start_line, end_line)
             VALUES (1, 1, 'UserController', 'class', 1, 20);
             INSERT INTO classes (file_id, package_id, class_name, kind, start_line, end_line)
             VALUES (2, 2, 'UserRepository', 'class', 1, 10);
             INSERT INTO file_deps (file_id, depends_on, dep_kind)
             VALUES (1, 2, 'import');",
        )
        .expect("seed");

        let rules = vec![SemanticRule {
            id:       "layer-violation".into(),
            sem_kind: SemanticKind::LayerViolation {
                from_pkg: "com.example.controller%".into(),
                to_pkg:   "com.example.repository%".into(),
            },
            severity: "error".into(),
            message:  "Controller must not import Repository".into(),
        }];

        let diags = eval_semantic_rules(&rules, &repo).expect("eval");
        assert_eq!(diags.len(), 1, "expected one layer-violation diagnostic");
        assert_eq!(diags[0].rule_id, "layer-violation");
    }

    #[test]
    fn test_sarif_structure() {
        let diags = vec![storage::DiagnosticWithPath {
            file_path:  "src/Foo.java".into(),
            rule_id:    "too-complex".into(),
            severity:   "error".into(),
            start_line: 10,
            end_line:   40,
            start_byte: 100,
            end_byte:   400,
            message:    "Method 'foo' is complex".into(),
        }];

        let log  = build_sarif(&diags);
        let json = serde_json::to_string_pretty(&log).expect("serialize");
        assert!(json.contains("2.1.0"));
        assert!(json.contains("too-complex"));
        assert!(json.contains("repo-analyzer"));
    }
}
