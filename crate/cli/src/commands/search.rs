use std::path::{Path, PathBuf};

use search::{fuzzy_search, open_or_create, SearchError};

#[derive(Debug, thiserror::Error)]
pub enum SearchCmdError {
    #[error("search error: {0}")]
    Search(#[from] SearchError),
    #[error("no search index found at {0} — run `repo-analyzer index` first")]
    NoIndex(String),
}

pub fn run(
    query: &str,
    db_path: Option<&Path>,
    repo_path: &Path,
    kind_filter: Option<&str>,
    limit: usize,
) -> Result<(), SearchCmdError> {
    let search_path = resolve_search_path(db_path, repo_path)?;
    let idx = open_or_create(&search_path)?;

    let hits = fuzzy_search(&idx, query, limit, kind_filter)?;

    if hits.is_empty() {
        println!("No symbols found for {:?}", query);
        return Ok(());
    }

    // Header
    println!("\n  {:<10} {:<40} package", "kind", "symbol");
    println!("  {}", "-".repeat(80));

    for hit in &hits {
        println!(
            "  {:<10} {:<40} {}",
            truncate(&hit.kind, 10),
            truncate(&hit.symbol, 40),
            hit.package,
        );
    }
    println!("\n{} result(s)", hits.len());
    Ok(())
}

fn resolve_search_path(
    db_path: Option<&Path>,
    repo_path: &Path,
) -> Result<PathBuf, SearchCmdError> {
    let base = if let Some(db) = db_path {
        db.parent()
            .unwrap_or(db)
            .to_path_buf()
    } else {
        repo_path.join(".repo-analyzer")
    };
    let search_path = base.join("search");
    if !search_path.exists() {
        return Err(SearchCmdError::NoIndex(search_path.display().to_string()));
    }
    Ok(search_path)
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_owned()
    } else {
        format!("{}…", &s[..max.saturating_sub(1)])
    }
}
