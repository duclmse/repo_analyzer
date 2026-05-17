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

pub fn run(root: &Path, min_complexity: u32) -> Result<(), ScanError> {
    if !root.exists() {
        return Err(ScanError::RootNotFound(root.to_owned()));
    }

    // Collect all Java files first (walkdir is single-threaded).
    let java_files: Vec<_> = WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map_or(false, |x| x == "java"))
        .map(|e| e.into_path())
        .collect();

    // Build the query set once; it is cheap to clone per-thread via Arc but
    // JavaQuerySet contains non-Clone tree-sitter Queries — build per-thread.
    let rows: Vec<MethodRow> = java_files
        .par_iter()
        .flat_map(|path| {
            // Per-worker state: each thread builds its own query set and interner.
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
                let class_name = interner
                    .resolve(class.name)
                    .unwrap_or("<unknown>")
                    .to_owned();
                for method in &class.methods {
                    let m = &method.metrics;
                    if m.cyclomatic_complexity < min_complexity {
                        continue;
                    }
                    out.push(MethodRow {
                        file:       file_str.clone(),
                        class:      class_name.clone(),
                        method:     interner
                            .resolve(method.name)
                            .unwrap_or("<unknown>")
                            .to_owned(),
                        cyclomatic: m.cyclomatic_complexity,
                        cognitive:  m.cognitive_complexity,
                        lines:      m.line_count,
                    });
                }
            }
            out
        })
        .collect();

    // Sort by cyclomatic complexity descending.
    let mut rows = rows;
    rows.sort_by(|a, b| b.cyclomatic.cmp(&a.cyclomatic));

    if rows.is_empty() {
        println!("No methods found.");
        return Ok(());
    }

    println!(
        "{:<60} {:<30} {:<30} {:>5} {:>5} {:>5}",
        "File", "Class", "Method", "Cycl", "Cogn", "Lines"
    );
    println!("{}", "-".repeat(135));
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

fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max {
        s
    } else {
        &s[s.len() - max..]
    }
}
