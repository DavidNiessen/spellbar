use std::path::PathBuf;

/// Errors from the store.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// SQLite reported an error.
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// The database folder could not be created.
    #[error("cannot create {path}: {source}")]
    Io {
        /// The folder.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// The database was written by a newer Spellbar with a schema this build does not know.
    #[error("database schema version {found} is newer than the supported version {supported}")]
    SchemaTooNew {
        /// Version found in the file.
        found: u32,
        /// Newest version this build can migrate to.
        supported: u32,
    },
    /// The clipboard history was encrypted with a different key than the one given, for
    /// example because the key in the OS keychain was lost and a new one was made. The
    /// content cannot be read; [`crate::Store::reset_clipboard`] deletes it so the history
    /// can start over with the new key.
    #[error("the clipboard history was encrypted with a different key")]
    ClipboardKeyMismatch,
    /// A copy is larger than [`crate::ClipboardOptions::max_item_bytes`] and was not stored.
    #[error("the copy is {size} bytes, more than the limit of {limit} bytes")]
    ClipTooLarge {
        /// Bytes of all formats of the copy together.
        size: u64,
        /// The limit.
        limit: u64,
    },
    /// A copy given to [`crate::ClipboardHistory::add`] is malformed (no formats, a duplicate
    /// or invalid format name, an empty identity).
    #[error("invalid clipboard copy: {reason}")]
    InvalidClip {
        /// What is wrong with it.
        reason: String,
    },
    /// Stored clipboard content failed authentication: it was damaged, tampered with, or
    /// encrypted with another key.
    #[error("clipboard item {clip_id} has unreadable {format} content")]
    Decryption {
        /// The clip.
        clip_id: i64,
        /// The format whose content could not be decrypted.
        format: String,
    },
    /// Clipboard content could not be encrypted (it exceeds what the cipher can encrypt in one
    /// message).
    #[error("clipboard content could not be encrypted")]
    Encryption,
    /// The operating system's random number generator failed, so no key or nonce could be
    /// made.
    #[error("the system random number generator failed: {0}")]
    Random(getrandom::Error),
}

/// Result type of the store.
pub type Result<T, E = Error> = std::result::Result<T, E>;
