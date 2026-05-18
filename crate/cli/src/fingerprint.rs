use std::path::Path;
use std::time::UNIX_EPOCH;
use ra_core::FileFingerprint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    /// Not in the index yet.
    New,
    /// In index; content has changed (hash differs).
    Changed,
    /// mtime/size differ but hash is identical — update metadata only.
    MetaOnly,
    /// Fingerprint matches exactly — skip entirely.
    Unchanged,
}

/// Compare the on-disk file against the stored fingerprint.
///
/// Fast path: if size and mtime both match, returns `Unchanged` with no I/O
/// beyond `fs::metadata`. BLAKE3 is only computed when mtime or size differs.
pub fn classify_file(
    path: &Path,
    stored: Option<&FileFingerprint>,
) -> Result<FileStatus, std::io::Error> {
    let meta = std::fs::metadata(path)?;
    let size = meta.len();
    let mtime = mtime_nanos(&meta);

    match stored {
        None => Ok(FileStatus::New),
        Some(fp) if fp.size == size && fp.modified == mtime => Ok(FileStatus::Unchanged),
        Some(fp) => {
            let bytes = std::fs::read(path)?;
            let hash: [u8; 32] = *blake3::hash(&bytes).as_bytes();
            if hash == fp.hash {
                Ok(FileStatus::MetaOnly)
            } else {
                Ok(FileStatus::Changed)
            }
        }
    }
}

/// Compute a full fingerprint for a file whose bytes are already in memory.
pub fn fingerprint_from_bytes(path: &Path, bytes: &[u8]) -> FileFingerprint {
    let (size, modified) = std::fs::metadata(path)
        .map(|m| (m.len(), mtime_nanos(&m)))
        .unwrap_or((bytes.len() as u64, 0));
    let hash: [u8; 32] = *blake3::hash(bytes).as_bytes();
    FileFingerprint { size, modified, hash }
}

fn mtime_nanos(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}
