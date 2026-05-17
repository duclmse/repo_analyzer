// mmap requires an unsafe block; this is the one sanctioned unsafe crate.
#![allow(unsafe_code)]

use std::path::Path;

pub use memmap2::Mmap;

#[derive(Debug, thiserror::Error)]
pub enum FrontendError {
    #[error("I/O error opening {path}: {source}")]
    Io { path: String, #[source] source: std::io::Error },
    #[error("file is empty: {0}")]
    EmptyFile(String),
}

/// Memory-map a file for zero-copy reading.
///
/// Returns a `Mmap` backed by the file. The mapping is read-only.
/// Callers must not retain the mapping after the file is deleted.
pub fn mmap_file(path: &Path) -> Result<Mmap, FrontendError> {
    let file = std::fs::File::open(path).map_err(|e| FrontendError::Io {
        path: path.display().to_string(),
        source: e,
    })?;
    if file.metadata().map(|m| m.len()).unwrap_or(0) == 0 {
        return Err(FrontendError::EmptyFile(path.display().to_string()));
    }
    // SAFETY: the file is valid and the mapping is read-only.
    // Modifications to the file on disk after mmap are UB, but we
    // treat input files as immutable during a scan session.
    unsafe { memmap2::MmapOptions::new().map(&file) }.map_err(|e| FrontendError::Io {
        path: path.display().to_string(),
        source: e,
    })
}
