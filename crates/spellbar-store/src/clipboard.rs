//! Clipboard history (CLIP-1, CLIP-2): what the user copied, encrypted at rest.
//!
//! A clip is one distinct copy: its [`ClipKind`], plaintext metadata for listing (times, copy
//! count, pin, source app, size, format names) and its content in one or more formats, each
//! encrypted on its own (see [`ClipboardKey`] for how). Copied content never reaches
//! SQLite unencrypted, and the metadata contains none of it. Listing reads only the metadata;
//! [`ClipboardHistory::format`] decrypts one format on demand.
//!
//! The store keeps no search index over clipboard content, since one would hold the content in
//! plaintext. The app decrypts text into memory to search it.
//!
//! ```
//! use spellbar_store::{ClipKind, ClipboardKey, ClipboardOptions, NewClip, Store};
//!
//! let store = Store::open_in_memory().unwrap();
//! let key = ClipboardKey::generate().unwrap(); // the app keeps this in the OS keychain
//! let clipboard = store.clipboard(key, ClipboardOptions::default()).unwrap();
//! let id = clipboard
//!     .add(&NewClip {
//!         kind: ClipKind::Text,
//!         formats: &[("text/plain", b"hello")],
//!         identity: b"hello",
//!         source_app_id: Some("org.example.editor"),
//!         source_app_name: Some("Editor"),
//!     })
//!     .unwrap();
//! assert_eq!(clipboard.list(10).unwrap()[0].id, id);
//! assert_eq!(clipboard.text(id).unwrap().as_deref(), Some("hello"));
//! ```

mod crypto;

use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use rusqlite::types::{FromSqlError, Type};
use rusqlite::{OptionalExtension, Row, Transaction, params};

pub use crypto::ClipboardKey;
use crypto::{HASH_LEN, Keys, NONCE_LEN};

use crate::{Error, Result, Store};

/// The metadata query, with the format names gathered from the covering index of
/// `clipboard_formats` (no blob is read). `$tail` adds the filter or order.
macro_rules! select_meta {
    ($tail:literal) => {
        concat!(
            "SELECT c.id, c.kind, c.created_at, c.last_copied_at, c.copy_count, c.pinned_at,
                    c.source_app_id, c.source_app_name, c.byte_size,
                    (SELECT group_concat(f.format, char(10) ORDER BY f.id)
                     FROM clipboard_formats f WHERE f.clip_id = c.id)
             FROM clipboard_clips c ",
            $tail
        )
    };
}

/// The format name of plain text, read by [`ClipboardHistory::text`].
pub const TEXT_FORMAT: &str = "text/plain";

/// Longest format name accepted, in bytes.
pub const MAX_FORMAT_NAME_BYTES: usize = 255;

/// What a clip holds, for its icon, preview and the type filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipKind {
    /// Plain text.
    Text,
    /// A URL.
    Link,
    /// A color value, such as `#ff8800`.
    Color,
    /// Rich text, usually HTML with a plain text alternative.
    Html,
    /// An image.
    Image,
    /// Files or folders, as a list of paths or file URLs.
    Files,
}

impl ClipKind {
    /// Every kind, in display order.
    pub const ALL: [Self; 6] = [
        Self::Text,
        Self::Link,
        Self::Color,
        Self::Html,
        Self::Image,
        Self::Files,
    ];

    /// The name stored in the database: `"text"`, `"link"`, `"color"`, `"html"`, `"image"`
    /// or `"files"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Link => "link",
            Self::Color => "color",
            Self::Html => "html",
            Self::Image => "image",
            Self::Files => "files",
        }
    }

    /// The kind with the stored name `name`, if there is one.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

impl fmt::Display for ClipKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A copy to add to the history.
#[derive(Clone, Copy)]
pub struct NewClip<'a> {
    /// What the copy holds.
    pub kind: ClipKind,
    /// The formats of the copy, in the order the source offered them (the preferred one
    /// first): a MIME-like name and its bytes, such as `"text/plain"`, `"text/html"`,
    /// `"image/png"`, `"image/png;thumbnail"` or `"text/uri-list"`. At least one; names must
    /// be distinct, non-empty, at most [`MAX_FORMAT_NAME_BYTES`] long and free of control
    /// characters. Every format is encrypted.
    pub formats: &'a [(&'a str, &'a [u8])],
    /// Bytes that identify the copy for de-duplication, usually the text or the PNG of an
    /// image. Never stored, only its keyed hash. Must not be empty.
    pub identity: &'a [u8],
    /// Bundle id, executable or desktop file id of the app the copy came from.
    pub source_app_id: Option<&'a str>,
    /// Display name of the app the copy came from.
    pub source_app_name: Option<&'a str>,
}

/// Shows the shape of the copy, never its content.
impl fmt::Debug for NewClip<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let formats: Vec<(&str, usize)> = self
            .formats
            .iter()
            .map(|(name, bytes)| (*name, bytes.len()))
            .collect();
        f.debug_struct("NewClip")
            .field("kind", &self.kind)
            .field("formats", &formats)
            .field("identity_len", &self.identity.len())
            .field("source_app_id", &self.source_app_id)
            .field("source_app_name", &self.source_app_name)
            .finish()
    }
}

/// A clip as listed: its metadata, without content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipMeta {
    /// The clip's id.
    pub id: i64,
    /// What it holds.
    pub kind: ClipKind,
    /// When it was first copied, Unix ms.
    pub created_at: i64,
    /// When it was last copied, Unix ms.
    pub last_copied_at: i64,
    /// How many times it was copied.
    pub copy_count: u32,
    /// When it was pinned, Unix ms; `None` if it is not pinned.
    pub pinned_at: Option<i64>,
    /// The app it was last copied from, if known.
    pub source_app_id: Option<String>,
    /// Display name of that app, if known.
    pub source_app_name: Option<String>,
    /// Bytes of all formats together, unencrypted.
    pub byte_size: u64,
    /// The names of its formats, in the order they were copied in.
    pub formats: Vec<String>,
}

impl ClipMeta {
    /// Whether the clip is pinned.
    pub fn is_pinned(&self) -> bool {
        self.pinned_at.is_some()
    }
}

/// Limits of the clipboard history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardOptions {
    /// Most unpinned clips kept; the least recently copied go first. Pinned clips do not
    /// count.
    pub max_items: usize,
    /// How long an unpinned clip is kept after it was last copied; `None` keeps clips until
    /// `max_items` pushes them out.
    pub retention: Option<Duration>,
    /// Largest copy stored, in bytes of all formats together. Larger copies are rejected with
    /// [`Error::ClipTooLarge`].
    pub max_item_bytes: usize,
}

impl Default for ClipboardOptions {
    /// 1000 clips, 30 days, 64 MiB per copy.
    fn default() -> Self {
        Self {
            max_items: 1000,
            retention: Some(Duration::from_hours(30 * 24)),
            max_item_bytes: 64 * 1024 * 1024,
        }
    }
}

/// The clipboard history, opened with its key by [`Store::clipboard`].
///
/// Cheap to clone; clones share the store's connection, the derived keys and the options.
/// `Debug` shows the options only, never key material.
#[derive(Clone)]
pub struct ClipboardHistory {
    store: Store,
    shared: Arc<Shared>,
}

struct Shared {
    keys: Keys,
    options: RwLock<ClipboardOptions>,
}

impl fmt::Debug for ClipboardHistory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClipboardHistory")
            .field("store", &self.store)
            .field("options", &self.options())
            .finish_non_exhaustive()
    }
}

impl Store {
    /// Opens the clipboard history with the key its content is encrypted with.
    ///
    /// The first call stores a key check value derived from `key`. Later calls compare
    /// against it and fail with [`Error::ClipboardKeyMismatch`] if `key` is a different key,
    /// for example because the keychain entry was lost and a new key was made: the existing
    /// clips cannot be read with it. [`Store::reset_clipboard`] then starts the history over.
    pub fn clipboard(
        &self,
        key: ClipboardKey,
        options: ClipboardOptions,
    ) -> Result<ClipboardHistory> {
        let keys = Keys::derive(&key);
        drop(key);
        {
            let mut conn = self.conn();
            let tx = conn.transaction()?;
            ensure_key(&tx, &keys)?;
            tx.commit()?;
        }
        Ok(ClipboardHistory {
            store: self.clone(),
            shared: Arc::new(Shared {
                keys,
                options: RwLock::new(options),
            }),
        })
    }

    /// Deletes every clip, pinned ones included, and the key check value, so the history can
    /// be opened with a new key. Returns the number of clips deleted. Needs no key: this is the
    /// way out when the key is lost.
    pub fn reset_clipboard(&self) -> Result<usize> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let deleted = tx.execute("DELETE FROM clipboard_clips", [])?;
        tx.execute("DELETE FROM clipboard_key_check", [])?;
        tx.commit()?;
        if deleted > 0 {
            log::info!("clipboard history reset, {deleted} clips deleted");
        }
        Ok(deleted)
    }
}

impl ClipboardHistory {
    /// Adds a copy and returns its clip's id.
    ///
    /// A copy whose identity matches a clip already in the history is not added again: that
    /// clip is bumped instead (last copied now, copy count up by one, and the source app
    /// replaced when the copy names one) and its id returned. Its kind and content stay as
    /// first copied.
    ///
    /// Copies larger than [`ClipboardOptions::max_item_bytes`] are rejected with
    /// [`Error::ClipTooLarge`], malformed ones with [`Error::InvalidClip`]. After storing, the
    /// history is pruned as by [`ClipboardHistory::prune`].
    pub fn add(&self, clip: &NewClip<'_>) -> Result<i64> {
        let options = self.options();
        let byte_size = validate(clip, &options)?;
        let keys = &self.shared.keys;
        let identity_hash = keys.identity_hash(clip.identity);

        // Copying the same thing again is common: bump it before spending time on encryption.
        let bumped = self.write(|tx, now| {
            let id = bump(tx, &identity_hash, clip, now)?;
            if id.is_some() {
                prune_in(tx, &options, now)?;
            }
            Ok(id)
        })?;
        if let Some(id) = bumped {
            return Ok(id);
        }

        // Encrypt without holding the connection.
        let sealed = clip
            .formats
            .iter()
            .map(|(format, bytes)| {
                let (nonce, ciphertext) = keys.encrypt(&identity_hash, format, bytes)?;
                Ok((*format, nonce, ciphertext))
            })
            .collect::<Result<Vec<_>>>()?;

        self.write(|tx, now| {
            // The same copy may have been added while the content was being encrypted.
            let id = match bump(tx, &identity_hash, clip, now)? {
                Some(id) => id,
                None => insert(tx, clip, &identity_hash, byte_size, &sealed, now)?,
            };
            prune_in(tx, &options, now)?;
            Ok(id)
        })
    }

    /// Up to `limit` clips: pinned ones first, most recently pinned first, then the others,
    /// most recently copied first. Reads no content.
    pub fn list(&self, limit: usize) -> Result<Vec<ClipMeta>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let conn = self.store.conn();
        let mut stmt = conn.prepare_cached(select_meta!(
            "ORDER BY c.pinned_at IS NULL, c.pinned_at DESC, c.last_copied_at DESC, c.id DESC
             LIMIT ?1"
        ))?;
        let rows = stmt.query_map([limit], meta_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// One clip's metadata, or `None` if there is no clip `id`.
    pub fn get(&self, id: i64) -> Result<Option<ClipMeta>> {
        let conn = self.store.conn();
        let mut stmt = conn.prepare_cached(select_meta!("WHERE c.id = ?1"))?;
        Ok(stmt.query_row([id], meta_from_row).optional()?)
    }

    /// Decrypts one format of a clip. `None` if there is no clip `id` or it has no such
    /// format; [`Error::Decryption`] if the stored content fails authentication.
    pub fn format(&self, id: i64, format: &str) -> Result<Option<Vec<u8>>> {
        let row = {
            let conn = self.store.conn();
            let mut stmt = conn.prepare_cached(
                "SELECT c.identity_hash, f.nonce, f.ciphertext
                 FROM clipboard_formats f JOIN clipboard_clips c ON c.id = f.clip_id
                 WHERE f.clip_id = ?1 AND f.format = ?2",
            )?;
            stmt.query_row(params![id, format], |row| {
                Ok((
                    row.get::<_, Vec<u8>>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                ))
            })
            .optional()?
        };
        let Some((identity_hash, nonce, ciphertext)) = row else {
            return Ok(None);
        };
        self.shared
            .keys
            .decrypt(&identity_hash, format, &nonce, &ciphertext)
            .map(Some)
            .ok_or_else(|| Error::Decryption {
                clip_id: id,
                format: format.to_owned(),
            })
    }

    /// Decrypts a clip's plain text (its [`TEXT_FORMAT`] format). Invalid UTF-8 is replaced
    /// with U+FFFD. `None` if there is no clip `id` or it has no plain text.
    pub fn text(&self, id: i64) -> Result<Option<String>> {
        Ok(self.format(id, TEXT_FORMAT)?.map(|bytes| {
            String::from_utf8(bytes).unwrap_or_else(|err| {
                let mut bytes = err.into_bytes();
                let text = String::from_utf8_lossy(&bytes).into_owned();
                zeroize::Zeroize::zeroize(&mut bytes);
                text
            })
        }))
    }

    /// Adds a format to a clip after it was copied, or replaces it: text the app derived from
    /// the copy, such as the text recognised in an image. Encrypted like the copy's own
    /// formats; the clip's size counts it. Returns whether clip `id` exists.
    pub fn set_format(&self, id: i64, format: &str, bytes: &[u8]) -> Result<bool> {
        if format.is_empty()
            || format.len() > MAX_FORMAT_NAME_BYTES
            || format.chars().any(char::is_control)
        {
            return Err(Error::InvalidClip {
                reason: format!("invalid format name {format:?}"),
            });
        }
        let identity_hash: Option<Vec<u8>> = {
            let conn = self.store.conn();
            conn.prepare_cached("SELECT identity_hash FROM clipboard_clips WHERE id = ?1")?
                .query_row([id], |row| row.get(0))
                .optional()?
        };
        let Some(identity_hash) = identity_hash else {
            return Ok(false);
        };
        let identity_hash: [u8; HASH_LEN] =
            identity_hash.try_into().map_err(|_| Error::Decryption {
                clip_id: id,
                format: format.to_owned(),
            })?;
        let (nonce, ciphertext) = self.shared.keys.encrypt(&identity_hash, format, bytes)?;
        let added = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
        self.write(|tx, _| {
            let old: Option<i64> = tx
                .prepare_cached(
                    "SELECT length(ciphertext) FROM clipboard_formats
                     WHERE clip_id = ?1 AND format = ?2",
                )?
                .query_row(params![id, format], |row| row.get(0))
                .optional()?;
            let inserted = tx
                .prepare_cached(
                    "INSERT INTO clipboard_formats (clip_id, format, nonce, ciphertext)
                     SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM clipboard_clips WHERE id = ?1)
                     ON CONFLICT (clip_id, format)
                     DO UPDATE SET nonce = excluded.nonce, ciphertext = excluded.ciphertext",
                )?
                .execute(params![id, format, nonce.as_slice(), ciphertext])?;
            if inserted == 0 {
                return Ok(false);
            }
            // The tag is 16 bytes of the ciphertext.
            let removed = old.map_or(0, |len| (len - 16).max(0));
            tx.prepare_cached(
                "UPDATE clipboard_clips SET byte_size = max(0, byte_size - ?2 + ?3) WHERE id = ?1",
            )?
            .execute(params![id, removed, added])?;
            Ok(true)
        })
    }

    /// Pins or unpins a clip. Pinned clips are listed first and never pruned. Pinning a
    /// pinned clip keeps its pin time. Returns whether clip `id` exists.
    pub fn set_pinned(&self, id: i64, pinned: bool) -> Result<bool> {
        let now = self.store.now();
        let conn = self.store.conn();
        let changed = conn
            .prepare_cached(
                "UPDATE clipboard_clips
                 SET pinned_at = CASE WHEN ?2 THEN coalesce(pinned_at, ?3) ELSE NULL END
                 WHERE id = ?1",
            )?
            .execute(params![id, pinned, now])?;
        Ok(changed > 0)
    }

    /// Records that a clip was copied again without a new copy going through
    /// [`ClipboardHistory::add`], for example when the app pastes it itself and ignores its
    /// own clipboard write: it moves to the top and its copy count goes up. Returns whether
    /// clip `id` exists.
    pub fn touch(&self, id: i64) -> Result<bool> {
        let now = self.store.now();
        let conn = self.store.conn();
        let changed = conn
            .prepare_cached(
                "UPDATE clipboard_clips
                 SET last_copied_at = max(last_copied_at, ?2), copy_count = copy_count + 1
                 WHERE id = ?1",
            )?
            .execute(params![id, now])?;
        Ok(changed > 0)
    }

    /// Deletes a clip and its content. Returns whether it existed.
    pub fn delete(&self, id: i64) -> Result<bool> {
        let conn = self.store.conn();
        let deleted = conn
            .prepare_cached("DELETE FROM clipboard_clips WHERE id = ?1")?
            .execute([id])?;
        Ok(deleted > 0)
    }

    /// Deletes every clip, or every unpinned one when `keep_pinned` is set. Returns the number
    /// deleted. The key stays the same.
    pub fn clear(&self, keep_pinned: bool) -> Result<usize> {
        let sql = if keep_pinned {
            "DELETE FROM clipboard_clips WHERE pinned_at IS NULL"
        } else {
            "DELETE FROM clipboard_clips"
        };
        let conn = self.store.conn();
        Ok(conn.prepare_cached(sql)?.execute([])?)
    }

    /// Deletes unpinned clips last copied longer ago than [`ClipboardOptions::retention`],
    /// then the least recently copied unpinned clips beyond [`ClipboardOptions::max_items`].
    /// Returns the number deleted. [`ClipboardHistory::add`] prunes on its own; the app calls
    /// this on a timer so retention applies while nothing is copied, and after changing the
    /// options.
    pub fn prune(&self) -> Result<usize> {
        let options = self.options();
        let now = self.store.now();
        let mut conn = self.store.conn();
        let tx = conn.transaction()?;
        let deleted = prune_in(&tx, &options, now)?;
        tx.commit()?;
        Ok(deleted)
    }

    /// The current limits.
    pub fn options(&self) -> ClipboardOptions {
        self.shared
            .options
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Replaces the limits, for this handle and its clones. They apply from the next
    /// [`ClipboardHistory::add`] or [`ClipboardHistory::prune`].
    pub fn set_options(&self, options: ClipboardOptions) {
        *self
            .shared
            .options
            .write()
            .unwrap_or_else(PoisonError::into_inner) = options;
    }

    /// Runs `f` in a write transaction, after checking that the history is still encrypted
    /// with this key (it may have been reset and opened with another key since).
    fn write<T>(&self, f: impl FnOnce(&Transaction<'_>, i64) -> Result<T>) -> Result<T> {
        let now = self.store.now();
        let mut conn = self.store.conn();
        let tx = conn.transaction()?;
        ensure_key(&tx, &self.shared.keys)?;
        let value = f(&tx, now)?;
        tx.commit()?;
        Ok(value)
    }
}

fn meta_from_row(row: &Row<'_>) -> rusqlite::Result<ClipMeta> {
    let kind: String = row.get(1)?;
    let kind = ClipKind::parse(&kind).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            1,
            Type::Text,
            Box::new(FromSqlError::Other(
                format!("unknown clipboard kind {kind:?}").into(),
            )),
        )
    })?;
    let formats: Option<String> = row.get(9)?;
    Ok(ClipMeta {
        id: row.get(0)?,
        kind,
        created_at: row.get(2)?,
        last_copied_at: row.get(3)?,
        copy_count: u32::try_from(row.get::<_, i64>(4)?.max(0)).unwrap_or(u32::MAX),
        pinned_at: row.get(5)?,
        source_app_id: row.get(6)?,
        source_app_name: row.get(7)?,
        byte_size: u64::try_from(row.get::<_, i64>(8)?).unwrap_or(0),
        formats: formats
            .map(|names| names.split('\n').map(str::to_owned).collect())
            .unwrap_or_default(),
    })
}

/// Checks a copy against the rules of [`NewClip`] and the size limit. Returns its size.
fn validate(clip: &NewClip<'_>, options: &ClipboardOptions) -> Result<u64> {
    let invalid = |reason: String| Err(Error::InvalidClip { reason });
    if clip.formats.is_empty() {
        return invalid("a copy needs at least one format".to_owned());
    }
    if clip.identity.is_empty() {
        return invalid("the identity of a copy must not be empty".to_owned());
    }
    let mut seen = HashSet::with_capacity(clip.formats.len());
    for (name, _) in clip.formats {
        if name.is_empty()
            || name.len() > MAX_FORMAT_NAME_BYTES
            || name.chars().any(char::is_control)
        {
            return invalid(format!("invalid format name {name:?}"));
        }
        if !seen.insert(*name) {
            return invalid(format!("format {name:?} appears twice"));
        }
    }
    let size = clip.formats.iter().fold(0_u64, |sum, (_, bytes)| {
        sum.saturating_add(u64::try_from(bytes.len()).unwrap_or(u64::MAX))
    });
    let limit = u64::try_from(options.max_item_bytes).unwrap_or(u64::MAX);
    if size > limit {
        return Err(Error::ClipTooLarge { size, limit });
    }
    Ok(size)
}

/// Stores the key check value if there is none yet, or compares it with the stored one.
fn ensure_key(tx: &Transaction<'_>, keys: &Keys) -> Result<()> {
    let stored: Option<Vec<u8>> = tx
        .prepare_cached("SELECT value FROM clipboard_key_check WHERE id = 1")?
        .query_row([], |row| row.get(0))
        .optional()?;
    match stored {
        Some(value) if keys.matches_check_value(&value) => Ok(()),
        Some(_) => Err(Error::ClipboardKeyMismatch),
        None => {
            // Clips without a check value cannot be verified; treat them as another key's.
            let has_clips: bool = tx
                .prepare_cached("SELECT EXISTS (SELECT 1 FROM clipboard_clips)")?
                .query_row([], |row| row.get(0))?;
            if has_clips {
                return Err(Error::ClipboardKeyMismatch);
            }
            tx.prepare_cached("INSERT INTO clipboard_key_check (id, value) VALUES (1, ?1)")?
                .execute([keys.check_value().as_slice()])?;
            Ok(())
        }
    }
}

/// Bumps the clip with this identity, if there is one, and returns its id.
fn bump(
    tx: &Transaction<'_>,
    identity_hash: &[u8; HASH_LEN],
    clip: &NewClip<'_>,
    now: i64,
) -> Result<Option<i64>> {
    // The source app is replaced as a pair so an id and a name never come from two copies.
    Ok(tx
        .prepare_cached(
            "UPDATE clipboard_clips
             SET last_copied_at = max(last_copied_at, ?2),
                 copy_count = copy_count + 1,
                 source_app_id =
                     CASE WHEN ?3 IS NULL AND ?4 IS NULL THEN source_app_id ELSE ?3 END,
                 source_app_name =
                     CASE WHEN ?3 IS NULL AND ?4 IS NULL THEN source_app_name ELSE ?4 END
             WHERE identity_hash = ?1
             RETURNING id",
        )?
        .query_row(
            params![
                identity_hash.as_slice(),
                now,
                clip.source_app_id,
                clip.source_app_name
            ],
            |row| row.get(0),
        )
        .optional()?)
}

/// Inserts a new clip with its encrypted formats and returns its id.
fn insert(
    tx: &Transaction<'_>,
    clip: &NewClip<'_>,
    identity_hash: &[u8; HASH_LEN],
    byte_size: u64,
    sealed: &[(&str, [u8; NONCE_LEN], Vec<u8>)],
    now: i64,
) -> Result<i64> {
    tx.prepare_cached(
        "INSERT INTO clipboard_clips (kind, identity_hash, created_at, last_copied_at,
             copy_count, pinned_at, source_app_id, source_app_name, byte_size)
         VALUES (?1, ?2, ?3, ?3, 1, NULL, ?4, ?5, ?6)",
    )?
    .execute(params![
        clip.kind.as_str(),
        identity_hash.as_slice(),
        now,
        clip.source_app_id,
        clip.source_app_name,
        i64::try_from(byte_size).unwrap_or(i64::MAX),
    ])?;
    let id = tx.last_insert_rowid();
    let mut stmt = tx.prepare_cached(
        "INSERT INTO clipboard_formats (clip_id, format, nonce, ciphertext)
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (format, nonce, ciphertext) in sealed {
        stmt.execute(params![id, format, nonce.as_slice(), ciphertext])?;
    }
    Ok(id)
}

/// Applies retention, then `max_items`, to unpinned clips. Returns the number deleted.
fn prune_in(tx: &Transaction<'_>, options: &ClipboardOptions, now: i64) -> Result<usize> {
    let mut deleted = 0;
    if let Some(retention) = options.retention {
        let cutoff = now.saturating_sub(i64::try_from(retention.as_millis()).unwrap_or(i64::MAX));
        deleted += tx
            .prepare_cached(
                "DELETE FROM clipboard_clips WHERE pinned_at IS NULL AND last_copied_at < ?1",
            )?
            .execute([cutoff])?;
    }
    let keep = i64::try_from(options.max_items).unwrap_or(i64::MAX);
    deleted += tx
        .prepare_cached(
            "DELETE FROM clipboard_clips WHERE pinned_at IS NULL AND id NOT IN (
                 SELECT id FROM clipboard_clips WHERE pinned_at IS NULL
                 ORDER BY last_copied_at DESC, id DESC LIMIT ?1
             )",
        )?
        .execute([keep])?;
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{Clock, ManualClock, StoreOptions};

    const MINUTE: Duration = Duration::from_mins(1);

    type Formats<'a> = &'a [(&'a str, &'a [u8])];

    fn key(byte: u8) -> ClipboardKey {
        ClipboardKey::from_bytes([byte; ClipboardKey::LEN])
    }

    fn open(options: ClipboardOptions) -> (Arc<ManualClock>, ClipboardHistory) {
        let clock = Arc::new(ManualClock::new(1_000_000));
        let store =
            Store::open_in_memory_with(StoreOptions::default(), clock.clone()).expect("open");
        let history = store.clipboard(key(1), options).expect("clipboard");
        (clock, history)
    }

    #[test]
    fn formats_can_be_added_later_encrypted() {
        let (_, history) = open(ClipboardOptions::default());
        let id = history
            .add(&NewClip {
                kind: ClipKind::Image,
                formats: &[("image/png", b"png bytes")],
                identity: b"png bytes",
                source_app_id: None,
                source_app_name: None,
            })
            .expect("add");
        assert!(
            history
                .set_format(id, "text/plain;recognized", b"Invoice 42")
                .expect("set")
        );
        assert_eq!(
            history
                .format(id, "text/plain;recognized")
                .expect("read")
                .as_deref(),
            Some(b"Invoice 42".as_slice())
        );
        assert!(
            history
                .set_format(id, "text/plain;recognized", b"Invoice")
                .expect("set")
        );
        assert_eq!(
            history
                .format(id, "text/plain;recognized")
                .expect("read")
                .as_deref(),
            Some(b"Invoice".as_slice())
        );
        let meta = history.get(id).expect("get").expect("clip");
        assert_eq!(meta.byte_size, 9 + 7);
        assert_eq!(meta.formats, ["image/png", "text/plain;recognized"]);
        assert!(
            !history
                .set_format(id + 1, "text/plain;recognized", b"x")
                .expect("set")
        );
        assert!(history.set_format(id, "", b"x").is_err());
    }

    /// Adds plain text whose identity is the text itself.
    fn add_text(history: &ClipboardHistory, text: &str) -> i64 {
        history
            .add(&NewClip {
                kind: ClipKind::Text,
                formats: &[(TEXT_FORMAT, text.as_bytes())],
                identity: text.as_bytes(),
                source_app_id: None,
                source_app_name: None,
            })
            .expect("add")
    }

    fn listed_ids(history: &ClipboardHistory) -> Vec<i64> {
        history
            .list(usize::MAX)
            .expect("list")
            .into_iter()
            .map(|clip| clip.id)
            .collect()
    }

    fn count(history: &ClipboardHistory, table: &str) -> i64 {
        history
            .store
            .conn()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .expect("count")
    }

    #[test]
    fn round_trips_every_kind_and_format() {
        let (clock, history) = open(ClipboardOptions::default());
        let png: Vec<u8> = (0..=255).cycle().take(4096).collect();
        let thumbnail = [0x89, b'P', b'N', b'G', 0, 0, 0, 0];
        let copies: [(ClipKind, Formats<'_>); 6] = [
            (ClipKind::Text, &[(TEXT_FORMAT, "Grüße 👋\n".as_bytes())]),
            (
                ClipKind::Link,
                &[
                    (TEXT_FORMAT, b"https://example.org/a?b=c"),
                    ("text/uri-list", b"https://example.org/a?b=c"),
                ],
            ),
            (ClipKind::Color, &[(TEXT_FORMAT, b"#ff8800")]),
            (
                ClipKind::Html,
                &[
                    ("text/html", b"<b>bold</b> text"),
                    (TEXT_FORMAT, b"bold text"),
                    ("text/rtf", b""),
                ],
            ),
            (
                ClipKind::Image,
                &[("image/png", &png), ("image/png;thumbnail", &thumbnail)],
            ),
            (
                ClipKind::Files,
                &[
                    (
                        "text/uri-list",
                        b"file:///tmp/a.txt\r\nfile:///tmp/b%20c.txt",
                    ),
                    (TEXT_FORMAT, b"/tmp/a.txt\n/tmp/b c.txt"),
                ],
            ),
        ];

        let mut ids = Vec::new();
        for (kind, formats) in copies {
            clock.advance(MINUTE);
            let id = history
                .add(&NewClip {
                    kind,
                    formats,
                    identity: formats[0].1,
                    source_app_id: Some("org.example.app"),
                    source_app_name: Some("Example"),
                })
                .expect("add");
            ids.push(id);

            let meta = history.get(id).expect("get").expect("exists");
            assert_eq!(meta.kind, kind);
            assert_eq!(meta.copy_count, 1);
            assert_eq!(meta.created_at, clock.now_ms());
            assert_eq!(meta.last_copied_at, clock.now_ms());
            assert!(!meta.is_pinned());
            assert_eq!(meta.source_app_id.as_deref(), Some("org.example.app"));
            assert_eq!(meta.source_app_name.as_deref(), Some("Example"));
            let names: Vec<&str> = formats.iter().map(|(name, _)| *name).collect();
            assert_eq!(meta.formats, names);
            let size: usize = formats.iter().map(|(_, bytes)| bytes.len()).sum();
            assert_eq!(meta.byte_size, size as u64);
            for (name, bytes) in formats {
                assert_eq!(
                    history.format(id, name).expect("decrypt").as_deref(),
                    Some(*bytes),
                    "{kind} {name}"
                );
            }
            assert_eq!(
                history.format(id, "application/x-none").expect("read"),
                None
            );
        }

        assert_eq!(
            history.text(ids[0]).expect("text").as_deref(),
            Some("Grüße 👋\n")
        );
        assert_eq!(
            history.text(ids[3]).expect("text").as_deref(),
            Some("bold text")
        );
        assert_eq!(history.text(ids[4]).expect("text"), None);
        // Newest first.
        let mut newest_first = ids.clone();
        newest_first.reverse();
        assert_eq!(listed_ids(&history), newest_first);
        assert_eq!(history.list(2).expect("list").len(), 2);

        assert_eq!(history.get(9999).expect("get"), None);
        assert_eq!(history.format(9999, TEXT_FORMAT).expect("read"), None);
        assert_eq!(history.text(9999).expect("read"), None);
    }

    #[test]
    fn text_replaces_invalid_utf8() {
        let (_, history) = open(ClipboardOptions::default());
        let id = history
            .add(&NewClip {
                kind: ClipKind::Text,
                formats: &[(TEXT_FORMAT, b"ok \xff")],
                identity: b"ok \xff",
                source_app_id: None,
                source_app_name: None,
            })
            .expect("add");
        assert_eq!(
            history.text(id).expect("text").as_deref(),
            Some("ok \u{fffd}")
        );
    }

    #[test]
    fn copying_again_bumps_instead_of_duplicating() {
        let (clock, history) = open(ClipboardOptions::default());
        let v1: [(&str, &[u8]); 2] = [("text/html", b"<p>v1</p>"), (TEXT_FORMAT, b"same text")];
        let v2: [(&str, &[u8]); 1] = [("text/html", b"<p>v2</p>")];
        let copy = |formats, source: Option<(&'static str, &'static str)>| NewClip {
            kind: ClipKind::Html,
            formats,
            identity: b"same text",
            source_app_id: source.map(|(id, _)| id),
            source_app_name: source.map(|(_, name)| name),
        };
        let first = history
            .add(&copy(&v1, Some(("org.example.editor", "Editor"))))
            .expect("add");
        let created = clock.now_ms();
        let other = add_text(&history, "something else");

        clock.advance(MINUTE);
        let again = history
            .add(&copy(&v2, Some(("org.example.browser", "Browser"))))
            .expect("add again");
        assert_eq!(again, first);
        assert_eq!(listed_ids(&history), [first, other]);
        let meta = history.get(first).expect("get").expect("exists");
        assert_eq!(meta.copy_count, 2);
        assert_eq!(meta.created_at, created);
        assert_eq!(meta.last_copied_at, clock.now_ms());
        assert_eq!(meta.source_app_id.as_deref(), Some("org.example.browser"));
        assert_eq!(meta.source_app_name.as_deref(), Some("Browser"));
        // The content stays as first copied.
        assert_eq!(
            history.format(first, "text/html").expect("read").as_deref(),
            Some(&b"<p>v1</p>"[..])
        );

        // A copy from an unknown app keeps the known source.
        clock.advance(MINUTE);
        assert_eq!(history.add(&copy(&v2, None)).expect("add"), first);
        let meta = history.get(first).expect("get").expect("exists");
        assert_eq!(meta.copy_count, 3);
        assert_eq!(meta.source_app_name.as_deref(), Some("Browser"));
        assert_eq!(count(&history, "clipboard_clips"), 2);
        assert_eq!(count(&history, "clipboard_formats"), 3);

        // Deleting a clip deletes its content.
        assert!(history.delete(first).expect("delete"));
        assert!(!history.delete(first).expect("delete again"));
        assert_eq!(count(&history, "clipboard_formats"), 1);
    }

    #[test]
    fn lists_pinned_first_then_by_last_copy() {
        let (clock, history) = open(ClipboardOptions::default());
        let mut ids = Vec::new();
        for text in ["a", "b", "c", "d"] {
            clock.advance(MINUTE);
            ids.push(add_text(&history, text));
        }
        let [a, b, c, d] = ids[..] else {
            unreachable!()
        };
        assert_eq!(listed_ids(&history), [d, c, b, a]);

        clock.advance(MINUTE);
        assert!(history.set_pinned(b, true).expect("pin"));
        clock.advance(MINUTE);
        assert!(history.set_pinned(a, true).expect("pin"));
        let pinned_at = clock.now_ms();
        clock.advance(MINUTE);
        // Pinning again keeps the pin time.
        assert!(history.set_pinned(a, true).expect("pin"));
        assert_eq!(
            history.get(a).expect("get").expect("exists").pinned_at,
            Some(pinned_at)
        );
        assert_eq!(listed_ids(&history), [a, b, d, c]);

        clock.advance(MINUTE);
        assert!(history.touch(c).expect("touch"));
        let meta = history.get(c).expect("get").expect("exists");
        assert_eq!((meta.copy_count, meta.last_copied_at), (2, clock.now_ms()));
        assert_eq!(listed_ids(&history), [a, b, c, d]);

        assert!(history.set_pinned(a, false).expect("unpin"));
        assert_eq!(listed_ids(&history), [b, c, d, a]);

        assert!(!history.set_pinned(9999, true).expect("pin"));
        assert!(!history.touch(9999).expect("touch"));
    }

    #[test]
    fn pins_survive_prune_and_clear() {
        let options = ClipboardOptions {
            max_items: 1,
            retention: Some(MINUTE),
            ..ClipboardOptions::default()
        };
        let (clock, history) = open(options);
        let pinned = add_text(&history, "pinned");
        history.set_pinned(pinned, true).expect("pin");
        clock.advance(MINUTE * 10);
        let a = add_text(&history, "a");
        let b = add_text(&history, "b");
        // Pinned clips are neither expired nor counted toward max_items.
        assert_eq!(listed_ids(&history), [pinned, b]);
        assert!(history.get(a).expect("get").is_none());

        clock.advance(MINUTE * 10);
        assert_eq!(history.prune().expect("prune"), 1);
        assert_eq!(listed_ids(&history), [pinned]);

        add_text(&history, "c");
        assert_eq!(history.clear(true).expect("clear"), 1);
        assert_eq!(listed_ids(&history), [pinned]);
        assert_eq!(history.clear(false).expect("clear"), 1);
        assert!(listed_ids(&history).is_empty());
        assert_eq!(count(&history, "clipboard_formats"), 0);
    }

    #[test]
    fn retention_expires_by_last_copy() {
        let options = ClipboardOptions {
            retention: Some(Duration::from_hours(24)),
            ..ClipboardOptions::default()
        };
        let (clock, history) = open(options);
        let old = add_text(&history, "old");
        let recopied = add_text(&history, "recopied");
        clock.advance(Duration::from_hours(20));
        let newer = add_text(&history, "newer");
        clock.advance(MINUTE);
        add_text(&history, "recopied");

        // Exactly the retention period old is kept; older is deleted.
        clock.advance(Duration::from_mins(4 * 60 - 1));
        assert_eq!(history.prune().expect("prune"), 0);
        clock.advance(Duration::from_millis(1));
        assert_eq!(history.prune().expect("prune"), 1);
        assert!(history.get(old).expect("get").is_none());
        assert_eq!(listed_ids(&history), [recopied, newer]);

        // Adding prunes too.
        clock.advance(Duration::from_hours(30));
        let fresh = add_text(&history, "fresh");
        assert_eq!(listed_ids(&history), [fresh]);

        // No retention keeps clips forever.
        history.set_options(ClipboardOptions {
            retention: None,
            ..ClipboardOptions::default()
        });
        clock.advance(Duration::from_hours(24 * 365 * 10));
        assert_eq!(history.prune().expect("prune"), 0);
        assert_eq!(listed_ids(&history), [fresh]);
    }

    #[test]
    fn max_items_drops_the_least_recently_copied() {
        let options = ClipboardOptions {
            max_items: 3,
            retention: None,
            ..ClipboardOptions::default()
        };
        let (clock, history) = open(options);
        let mut ids = Vec::new();
        for text in ["1", "2", "3"] {
            clock.advance(MINUTE);
            ids.push(add_text(&history, text));
        }
        // "1" was copied again, so "2" is now the least recently copied.
        clock.advance(MINUTE);
        assert!(history.touch(ids[0]).expect("touch"));
        clock.advance(MINUTE);
        let four = add_text(&history, "4");
        assert_eq!(listed_ids(&history), [four, ids[0], ids[2]]);

        // Clips copied at the same time go oldest id first.
        let five = add_text(&history, "5");
        let six = add_text(&history, "6");
        assert_eq!(listed_ids(&history), [six, five, four]);

        // Lowering the limit applies on the next prune; clones share the options.
        let clone = history.clone();
        clone.set_options(ClipboardOptions {
            max_items: 1,
            retention: None,
            ..ClipboardOptions::default()
        });
        assert_eq!(history.options().max_items, 1);
        assert_eq!(history.prune().expect("prune"), 2);
        assert_eq!(listed_ids(&history), [six]);
    }

    #[test]
    fn rejects_copies_above_the_size_limit() {
        let options = ClipboardOptions {
            max_item_bytes: 10,
            ..ClipboardOptions::default()
        };
        let (_, history) = open(options);
        let at_limit = NewClip {
            kind: ClipKind::Html,
            formats: &[("text/html", b"<b>x</b>"), (TEXT_FORMAT, b"xx")],
            identity: b"x",
            source_app_id: None,
            source_app_name: None,
        };
        let id = history.add(&at_limit).expect("at the limit");
        assert_eq!(history.get(id).expect("get").expect("exists").byte_size, 10);

        let over = NewClip {
            formats: &[("text/html", b"<b>xy</b>"), (TEXT_FORMAT, b"xy")],
            identity: b"xy",
            ..at_limit
        };
        let err = history.add(&over).expect_err("too large");
        assert!(
            matches!(
                err,
                Error::ClipTooLarge {
                    size: 11,
                    limit: 10
                }
            ),
            "{err}"
        );
        assert_eq!(listed_ids(&history), [id]);
    }

    #[test]
    fn rejects_malformed_copies() {
        let (_, history) = open(ClipboardOptions::default());
        let valid = NewClip {
            kind: ClipKind::Text,
            formats: &[(TEXT_FORMAT, b"x")],
            identity: b"x",
            source_app_id: None,
            source_app_name: None,
        };
        let long_name = "x".repeat(MAX_FORMAT_NAME_BYTES + 1);
        let longest_name = "x".repeat(MAX_FORMAT_NAME_BYTES);
        let malformed: [Formats<'_>; 5] = [
            &[],
            &[("", b"x")],
            &[("text/plain\n", b"x")],
            &[(&long_name, b"x")],
            &[(TEXT_FORMAT, b"x"), (TEXT_FORMAT, b"y")],
        ];
        for formats in malformed {
            let err = history
                .add(&NewClip { formats, ..valid })
                .expect_err("malformed");
            assert!(matches!(err, Error::InvalidClip { .. }), "{err}");
        }
        let err = history
            .add(&NewClip {
                identity: b"",
                ..valid
            })
            .expect_err("empty identity");
        assert!(matches!(err, Error::InvalidClip { .. }), "{err}");
        assert!(listed_ids(&history).is_empty());

        let odd = [
            ("text/plain; charset=utf-8", &b"x"[..]),
            (longest_name.as_str(), b"y"),
        ];
        history
            .add(&NewClip {
                formats: &odd,
                ..valid
            })
            .expect("valid names");
    }

    #[test]
    fn detects_a_wrong_key_and_starts_over_after_a_reset() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("spellbar.db");
        let id = {
            let store = Store::open(&path).expect("open");
            let history = store
                .clipboard(key(1), ClipboardOptions::default())
                .expect("clipboard");
            add_text(&history, "kept across restarts")
        };

        let store = Store::open(&path).expect("reopen");
        let history = store
            .clipboard(key(1), ClipboardOptions::default())
            .expect("same key");
        assert_eq!(
            history.text(id).expect("text").as_deref(),
            Some("kept across restarts")
        );

        let err = store
            .clipboard(key(2), ClipboardOptions::default())
            .expect_err("wrong key");
        assert!(matches!(err, Error::ClipboardKeyMismatch), "{err}");

        assert_eq!(store.reset_clipboard().expect("reset"), 1);
        let replaced = store
            .clipboard(key(2), ClipboardOptions::default())
            .expect("new key");
        assert!(listed_ids(&replaced).is_empty());
        let new = add_text(&replaced, "with the new key");
        assert_eq!(
            replaced.text(new).expect("text").as_deref(),
            Some("with the new key")
        );

        // A handle still holding the old key must not write next to the new key's clips.
        let err = history
            .add(&NewClip {
                kind: ClipKind::Text,
                formats: &[(TEXT_FORMAT, b"stale")],
                identity: b"stale",
                source_app_id: None,
                source_app_name: None,
            })
            .expect_err("stale key");
        assert!(matches!(err, Error::ClipboardKeyMismatch), "{err}");
        assert_eq!(listed_ids(&replaced), [new]);

        // Clips without a check value cannot be verified.
        store
            .conn()
            .execute("DELETE FROM clipboard_key_check", [])
            .expect("delete");
        let err = store
            .clipboard(key(2), ClipboardOptions::default())
            .expect_err("unverifiable");
        assert!(matches!(err, Error::ClipboardKeyMismatch), "{err}");
    }

    #[test]
    fn copied_content_never_reaches_the_file_in_plaintext() {
        fn contains(haystack: &[u8], needle: &[u8]) -> bool {
            haystack
                .windows(needle.len())
                .any(|window| window == needle)
        }
        fn files(path: &std::path::Path) -> Vec<Vec<u8>> {
            let mut wal = path.as_os_str().to_owned();
            wal.push("-wal");
            [path.to_path_buf(), wal.into()]
                .iter()
                .filter_map(|file| std::fs::read(file).ok())
                .collect()
        }

        let secret = "Zq7-unmistakable-copied-secret";
        let html = format!("<p>{secret}</p>");
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(secret.as_bytes());
        // A plaintext metadata value, to prove the scan finds what is there.
        let marker = "Kx4-plaintext-source-marker";

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("spellbar.db");
        {
            let store = Store::open(&path).expect("open");
            let history = store
                .clipboard(key(1), ClipboardOptions::default())
                .expect("clipboard");
            history
                .add(&NewClip {
                    kind: ClipKind::Html,
                    formats: &[
                        ("text/html", html.as_bytes()),
                        (TEXT_FORMAT, secret.as_bytes()),
                    ],
                    identity: secret.as_bytes(),
                    source_app_id: Some(marker),
                    source_app_name: None,
                })
                .expect("add");
            let image = history
                .add(&NewClip {
                    kind: ClipKind::Image,
                    formats: &[("image/png", &png)],
                    identity: &png,
                    source_app_id: None,
                    source_app_name: None,
                })
                .expect("add");
            history.delete(image).expect("delete");

            let on_disk = files(&path);
            assert!(on_disk.len() == 2, "expected the database and its WAL");
            assert!(
                on_disk
                    .iter()
                    .any(|bytes| contains(bytes, marker.as_bytes()))
            );
            for bytes in &on_disk {
                assert!(!contains(bytes, secret.as_bytes()));
            }
        }
        // Closing checkpoints the WAL into the file.
        let on_disk = files(&path);
        assert!(
            on_disk
                .iter()
                .any(|bytes| contains(bytes, marker.as_bytes()))
        );
        for bytes in &on_disk {
            assert!(!contains(bytes, secret.as_bytes()));
        }
    }

    #[test]
    fn tampered_content_fails_to_decrypt() {
        let (_, history) = open(ClipboardOptions::default());
        let a = add_text(&history, "first secret");
        let b = add_text(&history, "other secret");
        let html = history
            .add(&NewClip {
                kind: ClipKind::Html,
                formats: &[("text/html", b"<i>x</i>"), (TEXT_FORMAT, b"x")],
                identity: b"x",
                source_app_id: None,
                source_app_name: None,
            })
            .expect("add");
        let decryption_failed = |result: Result<Option<Vec<u8>>>, clip: i64| match result {
            Err(Error::Decryption { clip_id, .. }) => assert_eq!(clip_id, clip),
            other => panic!("expected a decryption error, got {other:?}"),
        };

        // Swap the nonce and ciphertext of two clips' rows.
        {
            let conn = history.store.conn();
            conn.execute_batch(&format!(
                "CREATE TEMP TABLE saved AS SELECT clip_id, nonce, ciphertext
                     FROM clipboard_formats WHERE clip_id IN ({a}, {b});
                 UPDATE clipboard_formats SET
                     nonce = (SELECT nonce FROM saved WHERE saved.clip_id <> clipboard_formats.clip_id),
                     ciphertext = (SELECT ciphertext FROM saved
                                   WHERE saved.clip_id <> clipboard_formats.clip_id)
                 WHERE clip_id IN ({a}, {b});"
            ))
            .expect("swap");
        }
        decryption_failed(history.format(a, TEXT_FORMAT), a);
        decryption_failed(history.format(b, TEXT_FORMAT), b);
        assert!(matches!(history.text(a), Err(Error::Decryption { .. })));

        // Swap the format names within a clip.
        {
            let conn = history.store.conn();
            conn.execute_batch(&format!(
                "UPDATE clipboard_formats SET format = 'swap' WHERE clip_id = {html} AND format = 'text/html';
                 UPDATE clipboard_formats SET format = 'text/html' WHERE clip_id = {html} AND format = 'text/plain';
                 UPDATE clipboard_formats SET format = 'text/plain' WHERE clip_id = {html} AND format = 'swap';"
            ))
            .expect("rename");
        }
        decryption_failed(history.format(html, "text/html"), html);
        decryption_failed(history.format(html, TEXT_FORMAT), html);

        // Flip one bit of a clip's ciphertext, nonce or identity hash.
        for (table, column) in [
            ("clipboard_formats", "ciphertext"),
            ("clipboard_formats", "nonce"),
            ("clipboard_clips", "identity_hash"),
        ] {
            let text = format!("secret behind {column}");
            let id = add_text(&history, &text);
            let key_column = if table == "clipboard_clips" {
                "id"
            } else {
                "clip_id"
            };
            {
                let conn = history.store.conn();
                let mut bytes: Vec<u8> = conn
                    .query_row(
                        &format!("SELECT {column} FROM {table} WHERE {key_column} = ?1"),
                        [id],
                        |row| row.get(0),
                    )
                    .expect("read");
                bytes[3] ^= 1;
                conn.execute(
                    &format!("UPDATE {table} SET {column} = ?2 WHERE {key_column} = ?1"),
                    params![id, bytes],
                )
                .expect("write");
            }
            decryption_failed(history.format(id, TEXT_FORMAT), id);
        }

        // A nonce of the wrong length is an error too, not a panic.
        let id = add_text(&history, "short nonce");
        history
            .store
            .conn()
            .execute(
                "UPDATE clipboard_formats SET nonce = substr(nonce, 1, 12) WHERE clip_id = ?1",
                [id],
            )
            .expect("truncate");
        decryption_failed(history.format(id, TEXT_FORMAT), id);
    }

    #[test]
    fn listing_reads_format_names_from_the_index() {
        let (_, history) = open(ClipboardOptions::default());
        let conn = history.store.conn();
        let mut stmt = conn
            .prepare(concat!(
                "EXPLAIN QUERY PLAN ",
                select_meta!("ORDER BY c.last_copied_at DESC LIMIT 10")
            ))
            .expect("plan");
        let details: Vec<String> = stmt
            .query_map([], |row| row.get(3))
            .expect("query")
            .collect::<rusqlite::Result<_>>()
            .expect("rows");
        let formats: Vec<&String> = details
            .iter()
            .filter(|detail| detail.contains(" f "))
            .collect();
        assert!(!formats.is_empty(), "{details:?}");
        assert!(
            formats
                .iter()
                .all(|detail| detail.contains("COVERING INDEX")),
            "{details:?}"
        );
    }

    #[test]
    fn handles_are_shareable_and_hide_secrets() {
        fn assert_send_sync<T: Send + Sync + Clone>() {}
        assert_send_sync::<ClipboardHistory>();

        let (_, history) = open(ClipboardOptions::default());
        let shown = format!("{history:?}");
        assert!(shown.contains("max_items"), "{shown}");
        assert!(
            !shown.contains("cipher") && !shown.contains("key"),
            "{shown}"
        );

        let clip = NewClip {
            kind: ClipKind::Text,
            formats: &[(TEXT_FORMAT, b"hidden words")],
            identity: b"hidden words",
            source_app_id: None,
            source_app_name: None,
        };
        let shown = format!("{clip:?}");
        assert!(
            shown.contains("text/plain") && !shown.contains("hidden"),
            "{shown}"
        );

        for kind in ClipKind::ALL {
            assert_eq!(ClipKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(ClipKind::parse("Text"), None);
    }
}
