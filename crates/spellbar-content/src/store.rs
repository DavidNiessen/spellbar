//! The full-text index on disk (`tantivy`): one document per file with its path, folders,
//! extension, kind, modification time and size, its name and text tokenised into folded words,
//! and the text stored for snippets.
//!
//! Words are split on anything that is not a letter or digit, folded to lower case without
//! accents, and words longer than 40 bytes dropped. A searched word matches the start of a
//! word, in the text or the name; exact words rank first (BM25), then prefixes, then name
//! matches count double.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use spellbar_platform::content_search::{Cancel, ContentMatch, ContentQuery};
use tantivy::collector::TopDocs;
use tantivy::query::{
    BooleanQuery, BoostQuery, ConstScoreQuery, FuzzyTermQuery, Occur, PhraseQuery, Query, TermQuery,
};
use tantivy::schema::{
    FAST, Field, IndexRecordOption, STORED, STRING, Schema, TextFieldIndexing, TextOptions, Value,
};
use tantivy::tokenizer::{
    AsciiFoldingFilter, LowerCaser, RemoveLongFilter, SimpleTokenizer, TextAnalyzer,
};
use tantivy::{Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, Term};

use crate::ContentKind;
use crate::snippet::{self, Terms};

/// Raised when the schema or the tokenising changes: an index of another version is deleted
/// and built again.
const VERSION: &str = "1";
const VERSION_FILE: &str = "spellbar-content-version";
const TOKENIZER: &str = "spellbar";
/// Memory for the writer's buffer, tantivy's minimum.
const WRITER_MEMORY: usize = 15_000_000;

/// What the index knows of a file, to tell whether it changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Known {
    pub modified: u64,
    pub size: u64,
    /// Its text could not be read.
    pub failed: bool,
}

/// A file to add or replace.
#[derive(Debug, Clone)]
pub(crate) struct Entry<'a> {
    pub path: &'a str,
    pub kind: ContentKind,
    pub modified: u64,
    pub size: u64,
    pub text: &'a str,
    pub failed: bool,
}

#[derive(Debug, Clone, Copy)]
struct Fields {
    path: Field,
    folder: Field,
    ext: Field,
    kind: Field,
    name: Field,
    body: Field,
    modified: Field,
    size: Field,
    failed: Field,
}

fn schema() -> (Schema, Fields) {
    let mut builder = Schema::builder();
    let words = TextOptions::default().set_indexing_options(
        TextFieldIndexing::default()
            .set_tokenizer(TOKENIZER)
            .set_index_option(IndexRecordOption::WithFreqsAndPositions),
    );
    let fields = Fields {
        path: builder.add_text_field("path", STRING | STORED | FAST),
        folder: builder.add_text_field("folder", STRING),
        ext: builder.add_text_field("ext", STRING),
        kind: builder.add_text_field("kind", STRING | STORED),
        name: builder.add_text_field("name", words.clone()),
        body: builder.add_text_field("body", words | STORED),
        modified: builder.add_u64_field("modified", FAST | STORED),
        size: builder.add_u64_field("size", FAST),
        failed: builder.add_u64_field("failed", FAST),
    };
    (builder.build(), fields)
}

fn analyzer() -> TextAnalyzer {
    TextAnalyzer::builder(SimpleTokenizer::default())
        .filter(RemoveLongFilter::limit(40))
        .filter(LowerCaser)
        .filter(AsciiFoldingFilter)
        .build()
}

/// The index of one folder.
pub(crate) struct Store {
    dir: PathBuf,
    index: Index,
    reader: IndexReader,
    writer: Option<IndexWriter>,
    fields: Fields,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl Store {
    /// Opens the index in `dir`, or creates it; an index of another version is replaced.
    pub(crate) fn open(dir: &Path) -> tantivy::Result<Self> {
        let version = std::fs::read_to_string(dir.join(VERSION_FILE)).unwrap_or_default();
        let (schema, fields) = schema();
        let index = if version.trim() == VERSION && dir.join("meta.json").is_file() {
            match Index::open_in_dir(dir) {
                Ok(index) if index.schema() == schema => Some(index),
                Ok(_) => None,
                Err(error) => {
                    log::warn!("cannot open the content index, building it again: {error}");
                    None
                }
            }
        } else {
            None
        };
        let index = if let Some(index) = index {
            index
        } else {
            if dir.exists() {
                std::fs::remove_dir_all(dir)?;
            }
            std::fs::create_dir_all(dir)?;
            let index = Index::create_in_dir(dir, schema)?;
            std::fs::write(dir.join(VERSION_FILE), VERSION)?;
            index
        };
        index.tokenizers().register(TOKENIZER, analyzer());
        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()?;
        Ok(Self {
            dir: dir.to_path_buf(),
            index,
            reader,
            writer: None,
            fields,
        })
    }

    fn writer(&mut self) -> tantivy::Result<&IndexWriter> {
        if self.writer.is_none() {
            self.writer = Some(self.index.writer_with_num_threads(1, WRITER_MEMORY)?);
        }
        Ok(self.writer.as_ref().expect("just made"))
    }

    /// Every indexed file and what is known of it, from the fast fields (no text is read).
    pub(crate) fn known(&self) -> tantivy::Result<HashMap<PathBuf, Known>> {
        let searcher = self.reader.searcher();
        let mut known = HashMap::new();
        for segment in searcher.segment_readers() {
            let fast = segment.fast_fields();
            let Some(paths) = fast.str("path")? else {
                continue;
            };
            let modified = fast.u64("modified")?;
            let size = fast.u64("size")?;
            let failed = fast.u64("failed")?;
            let mut path = String::new();
            for doc in segment.doc_ids_alive() {
                let Some(ord) = paths.term_ords(doc).next() else {
                    continue;
                };
                path.clear();
                if !paths.ord_to_str(ord, &mut path)? {
                    continue;
                }
                known.insert(
                    PathBuf::from(&path),
                    Known {
                        modified: modified.first(doc).unwrap_or(0),
                        size: size.first(doc).unwrap_or(0),
                        failed: failed.first(doc).unwrap_or(0) != 0,
                    },
                );
            }
        }
        Ok(known)
    }

    /// Adds a file, replacing what was indexed for it. Seen by searches after
    /// [`commit`](Self::commit).
    pub(crate) fn put(&mut self, entry: &Entry<'_>) -> tantivy::Result<()> {
        let fields = self.fields;
        let path = Path::new(entry.path);
        let mut doc = TantivyDocument::new();
        doc.add_text(fields.path, entry.path);
        for folder in path.ancestors().skip(1) {
            if let Some(folder) = folder.to_str().filter(|folder| !folder.is_empty()) {
                doc.add_text(fields.folder, folder);
            }
        }
        if let Some(ext) = path.extension().and_then(|ext| ext.to_str()) {
            doc.add_text(fields.ext, ext.to_lowercase());
        }
        doc.add_text(fields.kind, entry.kind.as_str());
        if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
            doc.add_text(fields.name, name);
        }
        doc.add_text(fields.body, entry.text);
        doc.add_u64(fields.modified, entry.modified);
        doc.add_u64(fields.size, entry.size);
        doc.add_u64(fields.failed, u64::from(entry.failed));
        let writer = self.writer()?;
        writer.delete_term(Term::from_field_text(fields.path, entry.path));
        writer.add_document(doc)?;
        Ok(())
    }

    /// Removes a file.
    pub(crate) fn remove(&mut self, path: &str) -> tantivy::Result<()> {
        let field = self.fields.path;
        self.writer()?
            .delete_term(Term::from_field_text(field, path));
        Ok(())
    }

    /// Removes every file.
    pub(crate) fn clear(&mut self) -> tantivy::Result<()> {
        self.writer()?.delete_all_documents()?;
        self.commit()
    }

    /// Makes the changes so far visible to searches and durable.
    pub(crate) fn commit(&mut self) -> tantivy::Result<()> {
        if let Some(writer) = &mut self.writer {
            writer.commit()?;
            self.reader.reload()?;
        }
        Ok(())
    }

    /// Indexed files.
    pub(crate) fn len(&self) -> u64 {
        self.reader.searcher().num_docs()
    }

    /// Bytes the index takes on disk.
    pub(crate) fn disk_bytes(&self) -> u64 {
        folder_size(&self.dir)
    }

    /// The files matching `query`, best first, with snippets.
    pub(crate) fn search(
        &self,
        query: &ContentQuery,
        cancel: &Cancel,
    ) -> tantivy::Result<Vec<ContentMatch>> {
        let terms = Terms::of(query);
        let Some(built) = self.build_query(query, &terms) else {
            return Ok(Vec::new());
        };
        let searcher = self.reader.searcher();
        let limit = query
            .limit
            .clamp(1, spellbar_platform::content_search::MAX_LIMIT);
        let hits = searcher.search(&built, &TopDocs::with_limit(limit).order_by_score())?;
        let mut found = Vec::with_capacity(hits.len());
        for (_, address) in hits {
            if cancel.is_cancelled() {
                break;
            }
            let doc: TantivyDocument = searcher.doc(address)?;
            let text = |field| doc.get_first(field).and_then(|value| value.as_str());
            let Some(path) = text(self.fields.path) else {
                continue;
            };
            let modified = doc
                .get_first(self.fields.modified)
                .and_then(|value| value.as_u64())
                .and_then(|secs| {
                    std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(secs))
                });
            found.push(ContentMatch {
                path: PathBuf::from(path),
                modified,
                snippet: text(self.fields.body).and_then(|body| snippet::snippet(body, &terms)),
                recognized: text(self.fields.kind) == Some(ContentKind::Image.as_str()),
            });
        }
        Ok(found)
    }

    fn build_query(&self, query: &ContentQuery, terms: &Terms) -> Option<BooleanQuery> {
        let fields = self.fields;
        let mut must: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        for word in &terms.words {
            let mut either: Vec<(Occur, Box<dyn Query>)> = Vec::new();
            for (field, boost) in [(fields.body, 1.0), (fields.name, 2.0)] {
                let term = Term::from_field_text(field, word);
                either.push((
                    Occur::Should,
                    Box::new(BoostQuery::new(
                        Box::new(TermQuery::new(term.clone(), IndexRecordOption::WithFreqs)),
                        boost,
                    )),
                ));
                either.push((
                    Occur::Should,
                    Box::new(ConstScoreQuery::new(
                        Box::new(FuzzyTermQuery::new_prefix(term, 0, false)),
                        0.5 * boost,
                    )),
                ));
            }
            must.push((Occur::Must, Box::new(BooleanQuery::new(either))));
        }
        for phrase in &terms.phrases {
            let mut either: Vec<(Occur, Box<dyn Query>)> = Vec::new();
            for field in [fields.body, fields.name] {
                let words: Vec<Term> = phrase
                    .iter()
                    .map(|word| Term::from_field_text(field, word))
                    .collect();
                let query: Box<dyn Query> = if words.len() == 1 {
                    Box::new(TermQuery::new(
                        words[0].clone(),
                        IndexRecordOption::WithFreqs,
                    ))
                } else {
                    Box::new(PhraseQuery::new(words))
                };
                either.push((Occur::Should, query));
            }
            must.push((Occur::Must, Box::new(BooleanQuery::new(either))));
        }
        if must.is_empty() {
            return None;
        }
        let any_of = |field: Field, values: Vec<String>| -> Option<(Occur, Box<dyn Query>)> {
            if values.is_empty() {
                return None;
            }
            let options = values
                .into_iter()
                .map(|value| {
                    let query: Box<dyn Query> = Box::new(TermQuery::new(
                        Term::from_field_text(field, &value),
                        IndexRecordOption::Basic,
                    ));
                    (Occur::Should, query)
                })
                .collect();
            Some((Occur::Must, Box::new(BooleanQuery::new(options))))
        };
        must.extend(any_of(fields.ext, query.clean_extensions()));
        // Folders are indexed as the system writes them; a folder from a query may be
        // written with the other separator (`C:\Users\me/Work` on Windows) or end in one.
        let folders = query
            .folders
            .iter()
            .filter_map(|folder| {
                let folder: PathBuf = folder.components().collect();
                folder.to_str().map(str::to_owned)
            })
            .collect();
        must.extend(any_of(fields.folder, folders));
        Some(BooleanQuery::new(must))
    }
}

fn folder_size(dir: &Path) -> u64 {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .filter_map(|entry| entry.metadata().ok())
            .filter(std::fs::Metadata::is_file)
            .map(|meta| meta.len())
            .sum()
    })
}
