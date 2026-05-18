use std::path::{Path, PathBuf};

use rules::{eval_metric_rules, eval_pattern_rules, eval_semantic_rules, load_rules, Diagnostic};
use storage::{all_file_ids_and_paths, clear_all_diagnostics, open, store_diagnostics,
              DiagnosticRow, StorageError};

#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    #[error("repo path does not exist: {0}")]
    RootNotFound(PathBuf),

    #[error("no index found at {0} — run `repo-analyzer index` first")]
    NoIndex(PathBuf),

    #[error("rules error: {0}")]
    Rules(#[from] rules::RulesError),

    #[error("storage error: {0}")]
    Storage(#[from] StorageError),
}

pub fn run(
    repo_path: &Path,
    db_path:   &Path,
    rules_dir: Option<&Path>,
    min_severity: &str,
) -> Result<bool, CheckError> {
    if !repo_path.exists() {
        return Err(CheckError::RootNotFound(repo_path.to_owned()));
    }

    if !db_path.exists() {
        return Err(CheckError::NoIndex(db_path.to_owned()));
    }

    // Use default rules dir if not specified.
    let default_rules = repo_path.join(".repo-analyzer").join("rules");
    let rules_dir = rules_dir.unwrap_or(&default_rules);

    // If no rules directory exists, print a note and exit cleanly.
    if !rules_dir.exists() {
        eprintln!("No rules directory found at {}. Create .repo-analyzer/rules/ with YAML rule files.", rules_dir.display());
        return Ok(true);
    }

    let rule_set = load_rules(rules_dir)?;
    let repo     = open(db_path)?;

    // Metric rules — DB only, no file I/O.
    let mut all_diags: Vec<Diagnostic> = eval_metric_rules(&rule_set.metric, &repo)?;

    // AST pattern rules — re-parse each file.
    if !rule_set.pattern.is_empty() {
        let file_pairs: Vec<(i64, PathBuf)> = all_file_ids_and_paths(&repo)?
            .into_iter()
            .map(|(id, p)| (id, PathBuf::from(p)))
            .collect();
        all_diags.extend(eval_pattern_rules(&rule_set.pattern, &file_pairs)?);
    }

    // Semantic rules — DB only.
    all_diags.extend(eval_semantic_rules(&rule_set.semantic, &repo)?);

    // Persist results.
    clear_all_diagnostics(&repo)?;
    let db_rows: Vec<DiagnosticRow> = all_diags.iter().map(|d| DiagnosticRow {
        file_id:    d.file_id,
        rule_id:    d.rule_id.clone(),
        severity:   d.severity.clone(),
        start_line: d.start_line,
        end_line:   d.end_line,
        start_byte: d.start_byte,
        end_byte:   d.end_byte,
        message:    d.message.clone(),
    }).collect();
    store_diagnostics(&repo, &db_rows)?;

    // Print filtered results.
    let shown: Vec<&Diagnostic> = all_diags.iter()
        .filter(|d| meets_min_severity(&d.severity, min_severity))
        .collect();

    if !shown.is_empty() {
        println!();
    }
    let mut errors = 0usize;
    let mut warnings = 0usize;
    for d in &shown {
        let label = d.severity.to_uppercase();
        let loc   = if d.start_line > 0 {
            format!("{}:{}", d.file_path, d.start_line + 1)
        } else {
            d.file_path.clone()
        };
        println!("{:<8} {:<45} [{}]  {}", label, loc, d.rule_id, d.message);
        match d.severity.as_str() {
            "error"   => errors   += 1,
            "warning" => warnings += 1,
            _         => {}
        }
    }

    let total = shown.len();
    if total > 0 {
        println!("\n{errors} error(s), {warnings} warning(s) found.");
    } else {
        println!("No violations found.");
    }

    Ok(errors == 0)
}

fn meets_min_severity(sev: &str, min: &str) -> bool {
    severity_rank(sev) >= severity_rank(min)
}

fn severity_rank(sev: &str) -> u8 {
    match sev {
        "info"    => 1,
        "warning" => 2,
        "error"   => 3,
        _         => 0,
    }
}
