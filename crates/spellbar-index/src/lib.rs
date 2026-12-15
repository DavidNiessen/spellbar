//! Spellbar's file index (FILE-1): the names and paths of the files below the user's roots,
//! searched in memory as the user types.
//!
//! - [`FileIndex`] owns the index and a background worker that loads it from disk, checks it
//!   against the roots, crawls what is new and follows changes with file system watchers.
//! - [`IndexPreferences`] says what is indexed; [`rules`] lists what is left out.
//! - [`Query`] parses what the user typed, with search operators ([`operators`], FILE-7);
//!   [`FileIndex::search`] returns the best matches.
//!
//! # Design
//!
//! The index is a compact tree in memory (see `tree`): 20 bytes per entry plus its folded
//! name, about 45 MB for a million files. Queries scan the names with SIMD substring search,
//! so even short queries over a million names take milliseconds and need no further index.
//! A name index does not need a full-text engine: content search (FILE-3, `spellbar-content`)
//! keeps one of its own, fed by this index's file lists and its changes
//! ([`FileIndex::subscribe`]). The tree is saved to one checked binary file, so a restart
//! only `stat`s folders to find what changed while Spellbar was not running.

mod crawl;
mod index;
pub mod operators;
mod prefs;
mod query;
pub mod rules;
mod snapshot;
mod text;
mod tree;
mod watch;

pub use index::{
    FileIndex, FileMatch, IndexChange, IndexPhase, IndexStatus, METADATA_CANDIDATES, SearchResults,
};
pub use prefs::{DEFAULT_EXCLUDED_NAMES, DEFAULT_MAX_ENTRIES, IndexPreferences};
pub use query::Query;
pub use text::{fold, natural_cmp};
