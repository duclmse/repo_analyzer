use std::path::{Path, PathBuf};

use storage::{class_refs_for, direct_subclasses, implementors, open, StorageError};

#[derive(Debug, thiserror::Error)]
pub enum GraphError {
    #[error("storage error: {0}")]
    Storage(#[from] StorageError),
    #[error("no index found at {0} — run `repo-analyzer index` first")]
    NoIndex(String),
}

pub fn run(
    class_name: &str,
    db_path: Option<&Path>,
    repo_path: &Path,
    _depth: u32,
    format: &str,
) -> Result<(), GraphError> {
    let db = resolve_db(db_path, repo_path)?;
    let repo = open(&db)?;

    // What this class extends / implements.
    let own_refs = class_refs_for(&repo, class_name)?;

    // Classes that extend or implement this one.
    let subs  = direct_subclasses(&repo, class_name)?;
    let impls = implementors(&repo, class_name)?;

    if format == "dot" {
        print_dot(class_name, &own_refs, &subs, &impls);
    } else {
        print_text(class_name, &own_refs, &subs, &impls);
    }

    Ok(())
}

fn print_text(
    class_name: &str,
    own_refs: &[(String, String)],
    subs: &[storage::ClassRow],
    impls: &[storage::ClassRow],
) {
    println!("{class_name}");

    for (target, kind) in own_refs {
        println!("  {kind}: {target}");
    }

    let all_subs: Vec<_> = subs.iter().chain(impls.iter()).collect();
    if !all_subs.is_empty() {
        println!("  subclasses/implementors:");
        for row in all_subs {
            println!("    {}  → {}", row.class_name, row.file_path);
        }
    }
}

fn print_dot(
    class_name: &str,
    own_refs: &[(String, String)],
    subs: &[storage::ClassRow],
    impls: &[storage::ClassRow],
) {
    println!("digraph {{");
    println!("  rankdir=BT;");
    for (target, kind) in own_refs {
        let style = if kind == "implements" { "dashed" } else { "solid" };
        println!("  \"{class_name}\" -> \"{target}\" [style={style}];");
    }
    for row in subs {
        println!("  \"{}\" -> \"{class_name}\" [style=solid];", row.class_name);
    }
    for row in impls {
        println!("  \"{}\" -> \"{class_name}\" [style=dashed];", row.class_name);
    }
    println!("}}");
}

fn resolve_db(db_path: Option<&Path>, repo_path: &Path) -> Result<PathBuf, GraphError> {
    if let Some(p) = db_path {
        if p.exists() {
            return Ok(p.to_path_buf());
        }
        return Err(GraphError::NoIndex(p.display().to_string()));
    }
    let default = repo_path.join(".repo-analyzer").join("index.db");
    if default.exists() {
        Ok(default)
    } else {
        Err(GraphError::NoIndex(default.display().to_string()))
    }
}
