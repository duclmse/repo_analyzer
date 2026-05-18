use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use frontend_java::{extract_file, JavaQuerySet};
use ra_core::Interner;
use rayon::prelude::*;
use storage::{open, writer_loop, WriterEvent};

use crate::fingerprint::{classify_file, fingerprint_from_bytes, FileStatus};

#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error("repo path does not exist: {0}")]
    RootNotFound(PathBuf),
    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),
    #[error("search error: {0}")]
    Search(#[from] search::SearchError),
    #[error("query build failed: {0}")]
    Query(#[from] frontend_java::JavaError),
    #[error("writer thread panicked")]
    WriterPanic,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[allow(dead_code)]
pub struct IndexStats {
    pub total_files:     usize,
    pub changed_files:   usize,
    pub unchanged_files: usize,
    pub total_loc:       u64,
    pub total_methods:   u64,
}

pub fn run(
    repo_path: &Path,
    db_path: &Path,
    rebuild_search: bool,
) -> Result<IndexStats, IndexError> {
    if !repo_path.exists() {
        return Err(IndexError::RootNotFound(repo_path.to_owned()));
    }

    // ── [1/3] Walk filesystem ────────────────────────────────────────────────
    let t_walk = Instant::now();
    let java_files: Vec<PathBuf> = ignore::WalkBuilder::new(repo_path)
        .follow_links(false)
        .build()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_type().is_some_and(|t| t.is_file())
                && e.path().extension().is_some_and(|x| x == "java")
        })
        .map(|e| e.into_path())
        .collect();

    let total_files = java_files.len();
    eprintln!(
        "[1/3] Walking filesystem...       {} files found ({:.3}s)",
        total_files,
        t_walk.elapsed().as_secs_f64()
    );

    // Open (or create) the DB and load all stored fingerprints upfront.
    // This is the only point where the main thread touches the DB before
    // handing ownership to the writer thread.
    let repo = open(db_path)?;
    let stored_fps = storage::load_all_fingerprints(&repo)?;
    let stored_paths: HashSet<String> = stored_fps.keys().cloned().collect();

    // ── [2/3] Parse (rayon parallel) ─────────────────────────────────────────
    let t_parse = Instant::now();

    let (tx, rx) = crossbeam_channel::bounded::<WriterEvent>(256);

    // Spawn writer thread — takes ownership of repo (and its Connection).
    let writer = thread::spawn(move || writer_loop(repo, rx));

    let loc_counter     = Arc::new(AtomicU64::new(0));
    let method_counter  = Arc::new(AtomicU64::new(0));
    let changed_counter = Arc::new(AtomicU64::new(0));

    let fps_arc = Arc::new(stored_fps);
    let tx_arc  = Arc::new(tx);

    let walked_paths: Vec<String> = java_files
        .par_iter()
        .filter_map(|path| {
            let path_str = path.display().to_string();
            let stored   = fps_arc.get(&path_str);

            let status = match classify_file(path, stored) {
                Ok(s) => s,
                Err(e) => {
                    tracing::warn!("fingerprint error {}: {e}", path.display());
                    return Some(path_str);
                }
            };

            match status {
                FileStatus::Unchanged => {
                    return Some(path_str);
                }
                FileStatus::MetaOnly => {
                    if let Ok(meta) = std::fs::metadata(path) {
                        let size  = meta.len();
                        let mtime = meta
                            .modified().ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_nanos() as u64)
                            .unwrap_or(0);
                        let _ = tx_arc.send(WriterEvent::MetaUpdate {
                            path: path_str.clone(),
                            size,
                            modified: mtime,
                        });
                    }
                    return Some(path_str);
                }
                FileStatus::New | FileStatus::Changed => {}
            }

            // Parse the file.
            changed_counter.fetch_add(1, Ordering::Relaxed);

            let bytes = match std::fs::read(path) {
                Ok(b) => b,
                Err(e) => {
                    tracing::warn!("read failed {}: {e}", path.display());
                    return Some(path_str);
                }
            };

            let lang    = tree_sitter_java::language();
            let queries = match JavaQuerySet::new(&lang) {
                Ok(q) => q,
                Err(e) => {
                    tracing::warn!("query build {}: {e}", path.display());
                    return Some(path_str);
                }
            };
            let mut interner = Interner::new();
            let mut ir = match extract_file(path, &bytes, &queries, &mut interner) {
                Ok(f) => f,
                Err(e) => {
                    tracing::warn!("parse failed {}: {e}", path.display());
                    return Some(path_str);
                }
            };

            ir.fingerprint = fingerprint_from_bytes(path, &bytes);

            let file_loc: u64  = ir.classes.iter()
                .flat_map(|c| c.methods.iter())
                .map(|m| m.metrics.line_count as u64)
                .sum();
            let file_methods: u64 = ir.classes.iter()
                .map(|c| c.methods.len() as u64)
                .sum();

            loc_counter.fetch_add(file_loc, Ordering::Relaxed);
            method_counter.fetch_add(file_methods, Ordering::Relaxed);

            let _ = tx_arc.send(WriterEvent::Batch(vec![ir], interner));
            Some(path_str)
        })
        .collect();

    let changed_files  = changed_counter.load(Ordering::Relaxed) as usize;
    let parse_elapsed  = t_parse.elapsed();

    eprintln!(
        "[2/3] Parsing (changed: {changed_files})...  {:.3}s",
        parse_elapsed.as_secs_f64()
    );

    // ── Deleted file detection ────────────────────────────────────────────────
    let walked_set: HashSet<&str> = walked_paths.iter().map(|s| s.as_str()).collect();
    for path in stored_paths.iter() {
        if !walked_set.contains(path.as_str()) {
            let _ = tx_arc.send(WriterEvent::Invalidate(path.clone()));
        }
    }

    // ── [3/3] Persist ─────────────────────────────────────────────────────────
    let t_persist = Instant::now();
    // Drop the Arc so the writer receives Shutdown when tx is dropped.
    drop(tx_arc);

    writer
        .join()
        .map_err(|_| IndexError::WriterPanic)?
        .map_err(IndexError::Storage)?;

    eprintln!(
        "[3/3] Persisting...               {:.3}s",
        t_persist.elapsed().as_secs_f64()
    );
    eprintln!("Index written to {}", db_path.display());

    let total_loc     = loc_counter.load(Ordering::Relaxed);
    let total_methods = method_counter.load(Ordering::Relaxed);
    let unchanged     = total_files.saturating_sub(changed_files);

    eprintln!(
        "Total: {} files | {} LOC | {} methods",
        total_files, total_loc, total_methods
    );

    // ── [4/4] Populate search index ──────────────────────────────────────────
    // Rebuild from DB whenever files changed or an explicit rebuild was requested.
    // Warm rescans with zero changes skip this step entirely.
    if changed_files > 0 || rebuild_search {
        let search_path = db_path
            .parent()
            .unwrap_or(db_path)
            .join("search");
        populate_search_index(db_path, &search_path, rebuild_search)?;
    }

    Ok(IndexStats {
        total_files,
        changed_files,
        unchanged_files: unchanged,
        total_loc,
        total_methods,
    })
}

fn populate_search_index(
    db_path: &Path,
    search_path: &Path,
    rebuild: bool,
) -> Result<(), IndexError> {
    let t = Instant::now();

    let mut idx = if rebuild {
        search::recreate(search_path)?
    } else {
        search::open_or_create(search_path)?
    };

    // Remove all existing docs then re-add from DB so the index stays consistent
    // with whatever was just persisted. (Tantivy has no upsert.)
    if !rebuild {
        // Delete all docs by writing over: drop and recreate is simpler, but
        // we need to keep incremental semantics. For now, full rebuild on any
        // change is the safe choice — incremental Tantivy deletes require
        // knowing the file_id of every changed file, which we'd need to track.
        // Instead, recreate on every non-trivial run (this is fast: < 1s for
        // 1 M LOC since it's just a DB SELECT + Tantivy write).
        idx = search::recreate(search_path)?;
    }

    let repo  = storage::open(db_path)?;
    let rows  = storage::query_all_symbols(&repo)?;
    let docs: Vec<search::SymbolDoc> = rows
        .into_iter()
        .map(|r| search::SymbolDoc {
            symbol:    r.symbol,
            fqn:       r.fqn,
            kind:      r.kind,
            package:   r.package,
            file_id:   r.file_id,
            entity_id: r.entity_id,
        })
        .collect();

    search::add_symbols(&mut idx, &docs)?;
    search::commit(&mut idx)?;

    eprintln!(
        "[4/4] Search index...             {} symbols ({:.3}s)",
        docs.len(),
        t.elapsed().as_secs_f64()
    );
    Ok(())
}
