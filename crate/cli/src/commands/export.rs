use std::path::{Path, PathBuf};

use rules::build_sarif;
use storage::{load_all_diagnostics, open, StorageError};

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("unsupported format '{0}'; only 'sarif' is supported")]
    UnsupportedFormat(String),
    #[error("storage error: {0}")]
    Storage(#[from] StorageError),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub fn run(
    db_path: &Path,
    repo_path: &Path,
    format: &str,
    output: Option<&Path>,
) -> Result<(), ExportError> {
    if format != "sarif" {
        return Err(ExportError::UnsupportedFormat(format.to_owned()));
    }

    let resolved_db = resolve_db_path(db_path, repo_path);
    let repo  = open(&resolved_db)?;
    let diags = load_all_diagnostics(&repo)?;
    let log   = build_sarif(&diags);
    let json  = serde_json::to_string_pretty(&log)?;

    match output {
        Some(path) => {
            std::fs::write(path, &json)?;
            eprintln!("SARIF written to {}", path.display());
        }
        None => println!("{json}"),
    }
    Ok(())
}

fn resolve_db_path(db_path: &Path, repo_path: &Path) -> PathBuf {
    if db_path.as_os_str().is_empty() {
        repo_path.join(".repo-analyzer").join("index.db")
    } else {
        db_path.to_owned()
    }
}
