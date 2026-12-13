//! Spellbar's own content index (FILE-3, FILE-5): the text of documents, source code, PDFs,
//! Office files and images below the folders file search indexes, kept in a full-text index
//! and searched by the words inside.
//!
//! - [`ContentIndexer`] runs a background worker at low priority that follows the file index
//!   ([`spellbar_index::FileIndex::subscribe`]): after a crawl or check it compares every
//!   file it reads with what it indexed (modification time and size), after a change only the
//!   folders and files that changed. It pauses on battery when asked to, and implements
//!   [`ContentIndex`](spellbar_platform::content_search::ContentIndex), so content search
//!   asks it like the system's index.
//! - [`extract`] reads the text of a file by its [`ContentKind`]: text in its encoding, RTF,
//!   PDF (`pdf-extract`), Office Open XML and `OpenDocument` (ZIP and XML), and images through
//!   the system's text recognition.
//! - The index itself is a `tantivy` index in the data folder; snippets ("why this result")
//!   come from the stored text, with every match marked.

pub mod extract;
mod indexer;
mod kinds;
mod snippet;
mod store;

pub use extract::{Recognizer, SystemRecognizer};
pub use indexer::{
    ContentIndexer, ContentPhase, ContentSettings, ContentStatus, DEFAULT_MAX_FILE_BYTES, NAME,
};
pub use kinds::ContentKind;
