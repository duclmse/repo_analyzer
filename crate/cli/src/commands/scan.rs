use frontend_java::{extract_file, JavaQuerySet};
use ra_core::Interner;
use rayon::prelude::*;
use std::path::Path;
use walkdir::WalkDir;

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("scan root does not exist: {0}")]
    RootNotFound(std::path::PathBuf),
    #[error("failed to build Java query set: {0}")]
    QueryBuild(#[from] frontend_java::JavaError),
    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

struct MethodRow {
    file:       String,
    class:      String,
    method:     String,
    cyclomatic: u32,
    cognitive:  u32,
    lines:      u32,
}

pub fn run(root: &Path, min_complexity: u32, fresh: bool) -> Result<(), ScanError> {
    if !root.exists() {
        return Err(ScanError::RootNotFound(root.to_owned()));
    }

    // Use the index DB when it exists and --fresh is not requested.
    let db_path = root.join(".repo-analyzer").join("index.db");
    if !fresh && db_path.exists() {
        return run_from_db(&db_path, min_complexity);
    }

    run_fresh(root, min_complexity)
}

fn run_from_db(db_path: &Path, min_complexity: u32) -> Result<(), ScanError> {
    let repo = storage::open(db_path)?;
    let rows = storage::high_complexity_methods(&repo, min_complexity)?;

    if rows.is_empty() {
        println!("No methods found.");
        return Ok(());
    }

    print_header();
    for r in &rows {
        println!(
            "{:<60} {:<30} {:<30} {:>5} {:>5} {:>5}",
            truncate(&r.file_path, 60),
            truncate(&r.class_name, 30),
            truncate(&r.method_name, 30),
            r.cyclomatic,
            r.cognitive,
            r.line_count,
        );
    }
    println!("\nTotal methods: {} (from index)", rows.len());
    Ok(())
}

fn run_fresh(root: &Path, min_complexity: u32) -> Result<(), ScanError> {
    let java_files: Vec<_> = WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map_or(false, |x| x == "java"))
        .map(|e| e.into_path())
        .collect();

    let rows: Vec<MethodRow> = java_files
        .par_iter()
        .flat_map(|path| {
            let lang = tree_sitter_java::language();
            let queries = match JavaQuerySet::new(&lang) {
                Ok(q) => q,
                Err(e) => {
                    tracing::warn!("query build failed on {}: {e}", path.display());
                    return vec![];
                }
            };
            let mut interner = Interner::new();

            let source = match std::fs::read(path) {
                Ok(b) => b,
                Err(e) => {
                    tracing::warn!("read failed {}: {e}", path.display());
                    return vec![];
                }
            };

            let file_ir = match extract_file(path, &source, &queries, &mut interner) {
                Ok(f) => f,
                Err(e) => {
                    tracing::warn!("parse failed {}: {e}", path.display());
                    return vec![];
                }
            };

            let file_str = path.display().to_string();
            let mut out = vec![];
            for class in &file_ir.classes {
                let class_name = interner.resolve(class.name).unwrap_or("<unknown>").to_owned();
                for method in &class.methods {
                    let m = &method.metrics;
                    if m.cyclomatic_complexity < min_complexity {
                        continue;
                    }
                    out.push(MethodRow {
                        file:       file_str.clone(),
                        class:      class_name.clone(),
                        method:     interner.resolve(method.name).unwrap_or("<unknown>").to_owned(),
                        cyclomatic: m.cyclomatic_complexity,
                        cognitive:  m.cognitive_complexity,
                        lines:      m.line_count,
                    });
                }
            }
            out
        })
        .collect();

    let mut rows = rows;
    rows.sort_by(|a, b| b.cyclomatic.cmp(&a.cyclomatic));

    if rows.is_empty() {
        println!("No methods found.");
        return Ok(());
    }

    print_header();
    for r in &rows {
        println!(
            "{:<60} {:<30} {:<30} {:>5} {:>5} {:>5}",
            truncate(&r.file, 60),
            truncate(&r.class, 30),
            truncate(&r.method, 30),
            r.cyclomatic,
            r.cognitive,
            r.lines,
        );
    }
    println!("\nTotal methods: {}", rows.len());
    Ok(())
}

fn print_header() {
    println!(
        "{:<60} {:<30} {:<30} {:>5} {:>5} {:>5}",
        "File", "Class", "Method", "Cycl", "Cogn", "Lines"
    );
    println!("{}", "-".repeat(135));
}

fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max { s } else { &s[s.len() - max..] }
}
