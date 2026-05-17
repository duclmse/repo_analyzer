use serde::{Deserialize, Serialize};
use string_interner::{DefaultStringInterner, DefaultSymbol, Symbol};

// ── ID newtypes ──────────────────────────────────────────────────────────────

macro_rules! id_newtype {
    ($name:ident) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
        pub struct $name(pub u32);
    };
}

id_newtype!(FileId);
id_newtype!(ClassId);
id_newtype!(MethodId);
id_newtype!(TypeId);
id_newtype!(PackageId);

/// Handle into the global string interner. Only meaningful relative to the
/// `Interner` that produced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct SymbolId(pub u32);

// ── String interner ──────────────────────────────────────────────────────────

pub struct Interner {
    inner: DefaultStringInterner,
}

impl Default for Interner {
    fn default() -> Self {
        Self { inner: DefaultStringInterner::default() }
    }
}

impl Interner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn intern(&mut self, s: &str) -> SymbolId {
        SymbolId(self.inner.get_or_intern(s).to_usize() as u32)
    }

    pub fn resolve(&self, id: SymbolId) -> Option<&str> {
        let sym = DefaultSymbol::try_from_usize(id.0 as usize)?;
        self.inner.resolve(sym)
    }

    pub fn resolve_or(&self, id: SymbolId, fallback: &'static str) -> &str {
        self.resolve(id).unwrap_or(fallback)
    }
}

// ── File fingerprint ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct FileFingerprint {
    pub size:     u64,
    pub modified: u64,
    pub hash:     [u8; 32],
}

// ── Error ────────────────────────────────────────────────────────────────────

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intern_and_resolve() {
        let mut interner = Interner::new();
        let id = interner.intern("hello");
        assert_eq!(interner.resolve(id), Some("hello"));
    }

    #[test]
    fn intern_deduplicates() {
        let mut interner = Interner::new();
        let a = interner.intern("world");
        let b = interner.intern("world");
        assert_eq!(a, b);
    }

    #[test]
    fn resolve_unknown_returns_none() {
        let interner = Interner::new();
        assert_eq!(interner.resolve(SymbolId(9999)), None);
    }
}
