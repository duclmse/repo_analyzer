use std::path::Path;

use tantivy::collector::TopDocs;
use tantivy::directory::MmapDirectory;
use tantivy::query::{BooleanQuery, FuzzyTermQuery, Occur, Query, RegexQuery, TermQuery};
use tantivy::schema::{
    Field, NumericOptions, Schema, SchemaBuilder, Term, TextOptions, Value, STORED, TEXT,
};
use tantivy::{Index, IndexWriter, ReloadPolicy, TantivyDocument};

// ── Error ─────────────────────────────────────────────────────────────────────

#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    #[error("tantivy error: {0}")]
    Tantivy(#[from] tantivy::TantivyError),
    #[error("tantivy query error: {0}")]
    Query(#[from] tantivy::query::QueryParserError),
    #[error("directory error: {0}")]
    Dir(String),
    #[error("regex query error: {0}")]
    Regex(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

// ── Types ─────────────────────────────────────────────────────────────────────

/// A symbol document to be added to the search index.
pub struct SymbolDoc {
    pub symbol:    String,
    pub fqn:       String,
    pub kind:      String, // "class" | "method" | "interface" | "enum" | …
    pub package:   String,
    pub file_id:   u64,
    pub entity_id: u64,
}

/// A search result hit.
pub struct SymbolHit {
    pub symbol:    String,
    pub fqn:       String,
    pub kind:      String,
    pub package:   String,
    pub file_id:   u64,
    pub entity_id: u64,
    pub score:     f32,
}

/// Schema field handles bundled together for convenience.
struct Fields {
    symbol:    Field,
    fqn:       Field,
    kind:      Field,
    package:   Field,
    file_id:   Field,
    entity_id: Field,
}

/// Handle to an open Tantivy index with a live writer.
pub struct SearchIndex {
    index:  Index,
    writer: IndexWriter,
    fields: Fields,
}

// ── Schema construction ───────────────────────────────────────────────────────

fn build_schema() -> (Schema, Fields) {
    let mut b: SchemaBuilder = Schema::builder();

    // TEXT | STORED: tokenised (lowercased, split on punctuation/whitespace)
    // so dots in FQNs are natural token separators.
    let text_stored: TextOptions = TEXT | STORED;
    // STRING | STORED: single-token (lowercased whole string, no splitting).
    // Used for exact/prefix/regex matching on kind and package.
    let string_stored: TextOptions = tantivy::schema::STRING | STORED;

    let f_symbol    = b.add_text_field("symbol",    text_stored.clone());
    let f_fqn       = b.add_text_field("fqn",       text_stored);
    let f_kind      = b.add_text_field("kind",      string_stored.clone());
    let f_package   = b.add_text_field("package",   string_stored);

    // file_id must be indexed (inverted index) so delete_term works.
    let file_id_opts = NumericOptions::default()
        .set_stored()
        .set_fast()
        .set_indexed();
    let entity_id_opts = NumericOptions::default()
        .set_stored()
        .set_fast();

    let f_file_id   = b.add_u64_field("file_id",   file_id_opts);
    let f_entity_id = b.add_u64_field("entity_id", entity_id_opts);

    let schema = b.build();
    let fields = Fields {
        symbol:    f_symbol,
        fqn:       f_fqn,
        kind:      f_kind,
        package:   f_package,
        file_id:   f_file_id,
        entity_id: f_entity_id,
    };
    (schema, fields)
}

// ── Index management ──────────────────────────────────────────────────────────

const WRITER_HEAP_BYTES: usize = 50_000_000; // 50 MB

/// Open an existing Tantivy index or create a fresh one at `path`.
pub fn open_or_create(path: &Path) -> Result<SearchIndex, SearchError> {
    std::fs::create_dir_all(path)?;
    let (schema, fields) = build_schema();
    let dir = MmapDirectory::open(path)
        .map_err(|e| SearchError::Dir(e.to_string()))?;
    let index = Index::open_or_create(dir, schema)?;
    let writer = index.writer(WRITER_HEAP_BYTES)?;
    Ok(SearchIndex { index, writer, fields })
}

/// Drop and recreate the index at `path` (used for --rebuild-search-index).
pub fn recreate(path: &Path) -> Result<SearchIndex, SearchError> {
    if path.exists() {
        std::fs::remove_dir_all(path)?;
    }
    open_or_create(path)
}

/// Add a batch of symbols to the index. Call `commit` afterwards.
pub fn add_symbols(index: &mut SearchIndex, docs: &[SymbolDoc]) -> Result<(), SearchError> {
    for d in docs {
        let mut doc = TantivyDocument::default();
        doc.add_text(index.fields.symbol,    &d.symbol);
        doc.add_text(index.fields.fqn,       &d.fqn);
        doc.add_text(index.fields.kind,      &d.kind);
        doc.add_text(index.fields.package,   &d.package);
        doc.add_u64(index.fields.file_id,    d.file_id);
        doc.add_u64(index.fields.entity_id,  d.entity_id);
        index.writer.add_document(doc)?;
    }
    Ok(())
}

/// Delete all documents for a given `file_id`. Call `commit` afterwards.
pub fn remove_file(index: &mut SearchIndex, file_id: u64) -> Result<(), SearchError> {
    let term = Term::from_field_u64(index.fields.file_id, file_id);
    index.writer.delete_term(term);
    Ok(())
}

/// Commit pending writes and make them visible to searchers.
pub fn commit(index: &mut SearchIndex) -> Result<(), SearchError> {
    index.writer.commit()?;
    Ok(())
}

// ── Search APIs ───────────────────────────────────────────────────────────────

/// Fuzzy symbol search. Tolerates up to 1 edit for queries ≤ 6 chars, 2 for longer.
///
/// Searches both the `symbol` and `fqn` fields and returns the union, sorted by
/// score descending.
pub fn fuzzy_search(
    index: &SearchIndex,
    query: &str,
    limit: usize,
    kind_filter: Option<&str>,
) -> Result<Vec<SymbolHit>, SearchError> {
    if query.is_empty() {
        return Ok(vec![]);
    }
    let q_lower = query.to_lowercase();
    let distance: u8 = if q_lower.len() <= 6 { 1 } else { 2 };

    let sym_term = Term::from_field_text(index.fields.symbol, &q_lower);
    let fqn_term = Term::from_field_text(index.fields.fqn,    &q_lower);

    let q_sym: Box<dyn Query> = Box::new(FuzzyTermQuery::new(sym_term, distance, true));
    let q_fqn: Box<dyn Query> = Box::new(FuzzyTermQuery::new(fqn_term, distance, true));

    let mut subqueries: Vec<(Occur, Box<dyn Query>)> =
        vec![(Occur::Should, q_sym), (Occur::Should, q_fqn)];

    if let Some(kind) = kind_filter {
        let kind_term = Term::from_field_text(index.fields.kind, kind);
        subqueries.push((Occur::Must, Box::new(TermQuery::new(
            kind_term,
            tantivy::schema::IndexRecordOption::Basic,
        ))));
    }

    let query = BooleanQuery::new(subqueries);
    run_query(index, &query, limit)
}

/// Prefix symbol search: returns all symbols whose name starts with `prefix`.
pub fn prefix_search(
    index: &SearchIndex,
    prefix: &str,
    limit: usize,
    kind_filter: Option<&str>,
) -> Result<Vec<SymbolHit>, SearchError> {
    if prefix.is_empty() {
        return Ok(vec![]);
    }
    let p_lower  = prefix.to_lowercase();
    let pattern  = format!("{}.*", regex_escape(&p_lower));

    let q_sym: Box<dyn Query> = Box::new(
        RegexQuery::from_pattern(&pattern, index.fields.symbol)
            .map_err(|e| SearchError::Regex(e.to_string()))?,
    );
    let q_fqn: Box<dyn Query> = Box::new(
        RegexQuery::from_pattern(&pattern, index.fields.fqn)
            .map_err(|e| SearchError::Regex(e.to_string()))?,
    );

    let mut subqueries: Vec<(Occur, Box<dyn Query>)> =
        vec![(Occur::Should, q_sym), (Occur::Should, q_fqn)];

    if let Some(kind) = kind_filter {
        let kind_term = Term::from_field_text(index.fields.kind, kind);
        subqueries.push((Occur::Must, Box::new(TermQuery::new(
            kind_term,
            tantivy::schema::IndexRecordOption::Basic,
        ))));
    }

    let query = BooleanQuery::new(subqueries);
    run_query(index, &query, limit)
}

// ── Internals ─────────────────────────────────────────────────────────────────

fn run_query(
    index: &SearchIndex,
    query: &dyn Query,
    limit: usize,
) -> Result<Vec<SymbolHit>, SearchError> {
    let reader = index.index
        .reader_builder()
        .reload_policy(ReloadPolicy::Manual)
        .try_into()?;
    let searcher = reader.searcher();

    let hits = searcher.search(query, &TopDocs::with_limit(limit))?;

    let mut results = Vec::with_capacity(hits.len());
    for (score, addr) in hits {
        let doc: TantivyDocument = searcher.doc(addr)?;
        results.push(doc_to_hit(&doc, &index.fields, score));
    }
    Ok(results)
}

fn doc_to_hit(doc: &TantivyDocument, fields: &Fields, score: f32) -> SymbolHit {
    SymbolHit {
        symbol:    get_str(doc, fields.symbol).to_owned(),
        fqn:       get_str(doc, fields.fqn).to_owned(),
        kind:      get_str(doc, fields.kind).to_owned(),
        package:   get_str(doc, fields.package).to_owned(),
        file_id:   get_u64(doc, fields.file_id),
        entity_id: get_u64(doc, fields.entity_id),
        score,
    }
}

fn get_str(doc: &TantivyDocument, field: Field) -> &str {
    doc.get_first(field)
        .and_then(|v| v.as_str())
        .unwrap_or("")
}

fn get_u64(doc: &TantivyDocument, field: Field) -> u64 {
    doc.get_first(field)
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
}

/// Escapes special regex metacharacters in `s`.
fn regex_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    for c in s.chars() {
        if matches!(c, '.' | '^' | '$' | '*' | '+' | '?' | '{' | '}' |
                       '[' | ']' | '(' | ')' | '|' | '\\')
        {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn make_index() -> (SearchIndex, TempDir) {
        let dir = TempDir::new().expect("tempdir");
        let idx = open_or_create(dir.path()).expect("open_or_create");
        (idx, dir)
    }

    fn insert_and_commit(idx: &mut SearchIndex, docs: &[SymbolDoc]) {
        add_symbols(idx, docs).expect("add_symbols");
        commit(idx).expect("commit");
    }

    #[test]
    fn test_schema_builds() {
        let (_idx, _dir) = make_index();
    }

    #[test]
    fn test_add_and_search_exact() {
        let (mut idx, _dir) = make_index();
        insert_and_commit(&mut idx, &[SymbolDoc {
            symbol:    "BeanFactory".to_owned(),
            fqn:       "org.springframework.BeanFactory".to_owned(),
            kind:      "class".to_owned(),
            package:   "org.springframework".to_owned(),
            file_id:   1,
            entity_id: 10,
        }]);

        let hits = fuzzy_search(&idx, "BeanFactory", 10, None).expect("search");
        assert!(!hits.is_empty(), "exact match must return results");
        assert_eq!(hits[0].symbol.to_lowercase(), "beanfactory");
    }

    #[test]
    fn test_fuzzy_match() {
        let (mut idx, _dir) = make_index();
        insert_and_commit(&mut idx, &[SymbolDoc {
            symbol:    "BeanFactory".to_owned(),
            fqn:       "org.springframework.BeanFactory".to_owned(),
            kind:      "class".to_owned(),
            package:   "org.springframework".to_owned(),
            file_id:   1,
            entity_id: 10,
        }]);

        // "BeenFactory" is edit-distance 1 from "BeanFactory" (e→a)
        let hits = fuzzy_search(&idx, "BeenFactory", 10, None).expect("fuzzy");
        assert!(!hits.is_empty(), "one-char typo should match");
    }

    #[test]
    fn test_prefix_match() {
        let (mut idx, _dir) = make_index();
        insert_and_commit(&mut idx, &[
            SymbolDoc {
                symbol:    "BeanFactory".to_owned(),
                fqn:       "org.springframework.BeanFactory".to_owned(),
                kind:      "class".to_owned(),
                package:   "org.springframework".to_owned(),
                file_id:   1,
                entity_id: 1,
            },
            SymbolDoc {
                symbol:    "BeanFactoryUtils".to_owned(),
                fqn:       "org.springframework.BeanFactoryUtils".to_owned(),
                kind:      "class".to_owned(),
                package:   "org.springframework".to_owned(),
                file_id:   2,
                entity_id: 2,
            },
        ]);

        let hits = prefix_search(&idx, "BeanFac", 10, None).expect("prefix");
        assert_eq!(hits.len(), 2, "prefix 'BeanFac' must match both BeanFactory variants");
    }

    #[test]
    fn test_remove_file() {
        let (mut idx, _dir) = make_index();
        insert_and_commit(&mut idx, &[
            SymbolDoc {
                symbol:    "Alpha".to_owned(),
                fqn:       "com.Alpha".to_owned(),
                kind:      "class".to_owned(),
                package:   "com".to_owned(),
                file_id:   1,
                entity_id: 1,
            },
            SymbolDoc {
                symbol:    "Beta".to_owned(),
                fqn:       "com.Beta".to_owned(),
                kind:      "class".to_owned(),
                package:   "com".to_owned(),
                file_id:   2,
                entity_id: 2,
            },
        ]);

        remove_file(&mut idx, 1).expect("remove_file");
        commit(&mut idx).expect("commit after remove");

        let hits = prefix_search(&idx, "Alpha", 10, None).expect("search after remove");
        assert!(hits.is_empty(), "Alpha (file_id=1) must be removed");

        let hits2 = prefix_search(&idx, "Beta", 10, None).expect("search beta");
        assert!(!hits2.is_empty(), "Beta (file_id=2) must still be present");
    }

    #[test]
    fn test_kind_filter() {
        let (mut idx, _dir) = make_index();
        insert_and_commit(&mut idx, &[
            SymbolDoc {
                symbol:    "Foo".to_owned(),
                fqn:       "com.Foo".to_owned(),
                kind:      "class".to_owned(),
                package:   "com".to_owned(),
                file_id:   1,
                entity_id: 1,
            },
            SymbolDoc {
                symbol:    "Foo".to_owned(),
                fqn:       "com.Bar.Foo".to_owned(),
                kind:      "method".to_owned(),
                package:   "com".to_owned(),
                file_id:   2,
                entity_id: 2,
            },
        ]);

        let hits = fuzzy_search(&idx, "Foo", 10, Some("class")).expect("kind filter");
        assert_eq!(hits.len(), 1, "kind=class filter must return 1 hit");
        assert_eq!(hits[0].kind, "class");
    }
}
