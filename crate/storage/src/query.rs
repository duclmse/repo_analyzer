use std::collections::HashMap;
use ra_core::{FileFingerprint, FileId};
use crate::{Repository, StorageError};

/// Read-only view returned by complexity queries.
pub struct MethodRow {
    pub file_path:   String,
    pub class_name:  String,
    pub method_name: String,
    pub cyclomatic:  u32,
    pub cognitive:   u32,
    pub max_nesting: u8,
    pub line_count:  u32,
    pub start_line:  u32,
    pub end_line:    u32,
    pub visibility:  String,
}

/// Returns the stored fingerprint for a single file path, if any.
pub fn lookup_fingerprint(
    repo: &Repository,
    path: &str,
) -> Result<Option<FileFingerprint>, StorageError> {
    let result = repo.conn.query_row(
        "SELECT hash, size, modified FROM files WHERE path = ?1",
        [path],
        |r| {
            let hash_bytes: Vec<u8> = r.get(0)?;
            let size:     i64       = r.get(1)?;
            let modified: i64       = r.get(2)?;
            Ok((hash_bytes, size as u64, modified as u64))
        },
    );
    match result {
        Ok((bytes, size, modified)) => {
            let mut hash = [0u8; 32];
            let len = bytes.len().min(32);
            hash[..len].copy_from_slice(&bytes[..len]);
            Ok(Some(FileFingerprint { size, modified, hash }))
        }
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(StorageError::Db(e)),
    }
}

/// Load all stored fingerprints in a single query. Used by the index command
/// to seed the in-memory map before the parallel walk — keeps rayon workers
/// off the DB connection entirely.
pub fn load_all_fingerprints(
    repo: &Repository,
) -> Result<HashMap<String, FileFingerprint>, StorageError> {
    let mut stmt = repo.conn.prepare(
        "SELECT path, hash, size, modified FROM files",
    )?;
    let rows = stmt.query_map([], |r| {
        let path:   String   = r.get(0)?;
        let bytes:  Vec<u8>  = r.get(1)?;
        let size:   i64      = r.get(2)?;
        let mtime:  i64      = r.get(3)?;
        Ok((path, bytes, size as u64, mtime as u64))
    })?;

    let mut map = HashMap::new();
    for row in rows {
        let (path, bytes, size, modified) = row?;
        let mut hash = [0u8; 32];
        let len = bytes.len().min(32);
        hash[..len].copy_from_slice(&bytes[..len]);
        map.insert(path, FileFingerprint { size, modified, hash });
    }
    Ok(map)
}

/// Returns all methods above `threshold` cyclomatic complexity, ordered
/// by complexity descending.
pub fn high_complexity_methods(
    repo: &Repository,
    threshold: u32,
) -> Result<Vec<MethodRow>, StorageError> {
    let mut stmt = repo.conn.prepare(
        "SELECT f.path, c.class_name, m.method_name,
                m.complexity, m.cognitive_complexity, m.max_nesting,
                m.line_count, m.start_line, m.end_line, m.visibility
         FROM methods m
         JOIN classes c ON c.id = m.class_id
         JOIN files   f ON f.id = c.file_id
         WHERE m.complexity >= ?1
         ORDER BY m.complexity DESC",
    )?;
    let rows = stmt.query_map([threshold], |r| {
        Ok(MethodRow {
            file_path:   r.get(0)?,
            class_name:  r.get(1)?,
            method_name: r.get(2)?,
            cyclomatic:  r.get::<_, i64>(3)? as u32,
            cognitive:   r.get::<_, i64>(4)? as u32,
            max_nesting: r.get::<_, i64>(5)? as u8,
            line_count:  r.get::<_, i64>(6)? as u32,
            start_line:  r.get::<_, i64>(7)? as u32,
            end_line:    r.get::<_, i64>(8)? as u32,
            visibility:  r.get(9)?,
        })
    })?;

    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// All (FileId, path) pairs stored in the DB. Used for deleted-file detection.
pub fn all_file_paths(repo: &Repository) -> Result<Vec<(FileId, String)>, StorageError> {
    let mut stmt = repo.conn.prepare("SELECT id, path FROM files")?;
    let rows = stmt.query_map([], |r| {
        let id: i64    = r.get(0)?;
        let path: String = r.get(1)?;
        Ok((FileId(id as u32), path))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
