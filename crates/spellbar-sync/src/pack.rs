//! Shareable packs (SET-11): quicklinks, snippets, script commands, AI commands, workflows,
//! window commands and layouts, and themes, shared through a git repository without any
//! server.
//!
//! A pack is a repository (or a folder) laid out like the config folder: `quicklinks.toml`,
//! `snippets.toml`, `ai-commands.toml` and `window-layouts.toml` with their usual lists,
//! `workflows/*.toml`, `scripts/*` and `themes/*.json`, and `spellbar-pack.json` at the root
//! (documented in `schemas/pack.v1.json`) that names and describes it.
//!
//! Installing writes each item into the user's own files, where it works like any other,
//! and records in `packs.toml` (in the config folder, so it syncs) which items the pack
//! owns, with a fingerprint of each as installed. That record is what makes updates and
//! removal safe:
//!
//! - an item with the ID of one the user made, or another pack owns, is a conflict the user
//!   decides (replace or keep theirs) in the preview;
//! - an update replaces owned items the user left alone; one the user changed since is a
//!   conflict;
//! - removing the pack deletes the owned items the user left alone, and keeps changed ones
//!   unless asked to remove them too;
//! - an item the pack replaced (one the user or another pack had with the same ID) keeps its
//!   version from before the install in the record, and removing the pack, or an update that
//!   drops the item, puts that version back instead of deleting it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use spellbar_config::list::{self, ListDocument};
use toml_edit::{ArrayOfTables, DocumentMut, Item as TomlItem, Table};

use crate::diff::{self, FileChange};
use crate::tree::{self, File, Tree};

/// The manifest at the root of a pack.
pub const MANIFEST_FILE: &str = "spellbar-pack.json";
/// The record of installed packs, in the config folder.
pub const PACKS_FILE: &str = "packs.toml";
/// The schema of the manifest.
pub const SCHEMA_URL: &str = "https://davidniessen.github.io/spellbar/schemas/pack.v1.json";
/// A pack file larger than this is refused.
const MAX_FILE_BYTES: u64 = 1024 * 1024;

const PACKS_HEADER: &str = "\
# Packs added in Spellbar and the items each one owns. Spellbar keeps this file;
# remove a pack in Settings › Store › Packs rather than here.
";

/// Why a pack could not be read, installed or removed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct PackError(pub String);

fn fail<T>(message: impl Into<String>) -> Result<T, PackError> {
    Err(PackError(message.into()))
}

/// What `spellbar-pack.json` says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackManifest {
    /// The schema, for editors.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// Lowercase letters, digits and dashes; unique among the packs a person adds.
    pub name: String,
    /// The pack's name for people.
    pub title: String,
    /// What it is for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Who keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// A version for people; updates follow the repository's commits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl PackManifest {
    /// Checks the name and title.
    ///
    /// # Errors
    ///
    /// Says what is wrong.
    pub fn check(&self) -> Result<(), PackError> {
        let valid = !self.name.is_empty()
            && self.name.len() <= 64
            && !self.name.starts_with('-')
            && !self.name.ends_with('-')
            && self
                .name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        if !valid {
            return fail(format!(
                "\"{}\" is not a pack name: use lowercase letters, digits and dashes",
                self.name
            ));
        }
        if self.title.trim().is_empty() {
            return fail("Give the pack a title");
        }
        if self.title.contains(['\n', '\r']) {
            return fail("The title must be one line");
        }
        Ok(())
    }
}

/// The kinds of items a pack holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "kebab-case")]
pub enum PackItemKind {
    /// `[[quicklinks]]` in `quicklinks.toml`.
    Quicklink,
    /// `[[snippets]]` in `snippets.toml`.
    Snippet,
    /// A file in `scripts/`.
    Script,
    /// `[[commands]]` in `ai-commands.toml`.
    AiCommand,
    /// A file in `workflows/`.
    Workflow,
    /// `[[commands]]` in `window-layouts.toml`.
    WindowCommand,
    /// `[[layouts]]` in `window-layouts.toml`.
    WindowLayout,
    /// A file in `themes/`.
    Theme,
}

/// Where items of a kind live.
#[derive(Debug, Clone, Copy)]
enum Location {
    /// Entries of a list in a TOML file.
    List {
        file: &'static str,
        key: &'static str,
        fallback: &'static str,
    },
    /// Files in a folder, by name; the ID is the name without `extension`.
    Folder {
        folder: &'static str,
        extension: Option<&'static str>,
    },
}

impl PackItemKind {
    /// Every kind, in the order previews list them.
    pub const ALL: [Self; 8] = [
        Self::Quicklink,
        Self::Snippet,
        Self::Script,
        Self::AiCommand,
        Self::Workflow,
        Self::WindowCommand,
        Self::WindowLayout,
        Self::Theme,
    ];

    fn location(self) -> Location {
        match self {
            Self::Quicklink => Location::List {
                file: "quicklinks.toml",
                key: "quicklinks",
                fallback: "quicklink",
            },
            Self::Snippet => Location::List {
                file: "snippets.toml",
                key: "snippets",
                fallback: "snippet",
            },
            Self::AiCommand => Location::List {
                file: "ai-commands.toml",
                key: "commands",
                fallback: "ai-command",
            },
            Self::WindowCommand => Location::List {
                file: "window-layouts.toml",
                key: "commands",
                fallback: "command",
            },
            Self::WindowLayout => Location::List {
                file: "window-layouts.toml",
                key: "layouts",
                fallback: "layout",
            },
            Self::Workflow => Location::Folder {
                folder: "workflows",
                extension: Some(".toml"),
            },
            Self::Script => Location::Folder {
                folder: "scripts",
                extension: None,
            },
            Self::Theme => Location::Folder {
                folder: "themes",
                extension: Some(".json"),
            },
        }
    }

    /// Whether `path` (relative to a pack's root) is where items of some kind live.
    fn is_pack_path(path: &str) -> bool {
        path == MANIFEST_FILE
            || Self::ALL.iter().any(|kind| match kind.location() {
                Location::List { file, .. } => path == file,
                Location::Folder { folder, .. } => path
                    .strip_prefix(folder)
                    .and_then(|rest| rest.strip_prefix('/'))
                    .is_some_and(|name| !name.contains('/')),
            })
    }
}

/// An item's kind and ID, which name it in a pack and in the user's files.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ItemKey {
    /// The kind.
    pub kind: PackItemKind,
    /// The ID: the entry's `id`, or the file name (without `.toml` or `.json`).
    pub id: String,
}

/// An item's content.
#[derive(Debug, Clone)]
enum Content {
    Entry(Table),
    File(File),
}

/// One item read from a pack or the config folder.
#[derive(Debug, Clone)]
pub struct Item {
    key: ItemKey,
    name: String,
    content: Content,
}

impl Item {
    /// Its kind and ID.
    pub fn key(&self) -> &ItemKey {
        &self.key
    }

    /// Its name for people.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// A fingerprint of what it holds, comments and formatting aside for entries.
    fn fingerprint(&self) -> String {
        let bytes = match &self.content {
            Content::Entry(table) => canonical(table).into_bytes(),
            Content::File(file) => file.bytes.clone(),
        };
        Sha256::digest(&bytes)
            .iter()
            .fold(String::new(), |mut out, byte| {
                use std::fmt::Write as _;
                let _ = write!(out, "{byte:02x}");
                out
            })
    }

    /// The text people see in previews.
    fn text(&self) -> String {
        match &self.content {
            Content::Entry(table) => entry_text(table),
            Content::File(file) => file
                .as_text()
                .map_or_else(|| "(not text)".to_owned(), ToOwned::to_owned),
        }
    }
}

/// The entry as a one-entry TOML list, the way it would be written.
fn entry_text(table: &Table) -> String {
    let mut table = table.clone();
    table.decor_mut().clear();
    let mut list = ArrayOfTables::new();
    list.push(table);
    let mut document = DocumentMut::new();
    document.insert("entry", TomlItem::ArrayOfTables(list));
    document.to_string()
}

/// The entry's values, without comments or formatting.
fn canonical(table: &Table) -> String {
    toml_edit::de::from_str::<serde_json::Value>(&entry_text(table))
        .map_or_else(|_| entry_text(table), |value| value.to_string())
}

/// Where items are read from: the config folder, a pack folder or a pack's commit.
pub trait Files {
    /// The bytes of the file at `path`, or `None` when there is none.
    ///
    /// # Errors
    ///
    /// Says why it cannot be read.
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, String>;
    /// The names of the files in `folder`, sorted.
    ///
    /// # Errors
    ///
    /// Says why it cannot be listed.
    fn list(&self, folder: &str) -> Result<Vec<String>, String>;
}

/// A folder on this computer: the config folder, or a pack that is not in git.
#[derive(Debug, Clone, Copy)]
pub struct Folder<'a>(pub &'a Path);

impl Files for Folder<'_> {
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        let full = self.0.join(path);
        match fs::metadata(&full) {
            Ok(metadata) if metadata.len() > MAX_FILE_BYTES => {
                Err(format!("{path} is larger than {MAX_FILE_BYTES} bytes"))
            }
            Ok(metadata) if metadata.is_file() => fs::read(&full)
                .map(Some)
                .map_err(|error| format!("{path}: {error}")),
            Ok(_) => Ok(None),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("{path}: {error}")),
        }
    }

    fn list(&self, folder: &str) -> Result<Vec<String>, String> {
        let Ok(entries) = fs::read_dir(self.0.join(folder)) else {
            return Ok(Vec::new());
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| !name.starts_with('.'))
            .collect();
        names.sort();
        Ok(names)
    }
}

impl Files for spellbar_market::git::Snapshot {
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        spellbar_market::git::Snapshot::read(self, path, MAX_FILE_BYTES).map_err(|error| error.0)
    }

    fn list(&self, folder: &str) -> Result<Vec<String>, String> {
        spellbar_market::git::Snapshot::list(self, folder).map_err(|error| error.0)
    }
}

/// The items in `files`, and problems with the ones that could not be read.
///
/// # Errors
///
/// Fails when a file cannot be read at all.
pub fn read_items(files: &dyn Files) -> Result<(Vec<Item>, Vec<String>), PackError> {
    let mut items = Vec::new();
    let mut problems = Vec::new();
    let mut documents: BTreeMap<&str, Option<DocumentMut>> = BTreeMap::new();
    for kind in PackItemKind::ALL {
        match kind.location() {
            Location::List {
                file,
                key,
                fallback,
            } => {
                if !documents.contains_key(file) {
                    let parsed = read_document(files, file, &mut problems)?;
                    documents.insert(file, parsed);
                }
                let Some(document) = documents.get(file).cloned().flatten() else {
                    continue;
                };
                let list =
                    ListDocument::parse(key, fallback, &document.to_string()).map_err(PackError)?;
                match list.entries() {
                    Ok(entries) => {
                        for (id, table) in entries {
                            let Some(id) = id else {
                                problems.push(format!(
                                    "{file}: an entry of [[{key}]] has no ID or name, or one taken already"
                                ));
                                continue;
                            };
                            let name = list::string(table, "name").unwrap_or(&id).to_owned();
                            items.push(Item {
                                key: ItemKey { kind, id },
                                name,
                                content: Content::Entry(table.clone()),
                            });
                        }
                    }
                    Err(error) => problems.push(format!("{file}: {error}")),
                }
            }
            Location::Folder { folder, extension } => {
                for name in files.list(folder).map_err(PackError)? {
                    let id = match extension {
                        Some(extension) => match name.strip_suffix(extension) {
                            Some(id) if !id.is_empty() => id.to_owned(),
                            _ => continue,
                        },
                        None => name.clone(),
                    };
                    let path = format!("{folder}/{name}");
                    if !tree::is_safe_path(&path) {
                        continue;
                    }
                    let Some(bytes) = files.read(&path).map_err(PackError)? else {
                        continue;
                    };
                    items.push(Item {
                        name: file_name_of(kind, &bytes).unwrap_or_else(|| id.clone()),
                        key: ItemKey {
                            kind,
                            id: id.clone(),
                        },
                        content: Content::File(File {
                            bytes,
                            executable: kind == PackItemKind::Script,
                        }),
                    });
                }
            }
        }
    }
    Ok((items, problems))
}

/// The TOML document at `file`; `None` when it is missing or (noted in `problems`) cannot
/// be read.
fn read_document(
    files: &dyn Files,
    file: &str,
    problems: &mut Vec<String>,
) -> Result<Option<DocumentMut>, PackError> {
    let Some(bytes) = files.read(file).map_err(PackError)? else {
        return Ok(None);
    };
    let parsed = String::from_utf8(bytes)
        .map_err(|error| error.to_string())
        .and_then(|text| {
            text.parse::<DocumentMut>()
                .map_err(|error| error.to_string())
        });
    Ok(parsed
        .inspect_err(|error| problems.push(format!("{file}: {error}")))
        .ok())
}

/// Reads `spellbar-pack.json` from `files`.
///
/// # Errors
///
/// Fails when it is missing or not valid.
pub fn read_manifest(files: &dyn Files) -> Result<PackManifest, PackError> {
    let Some(bytes) = files.read(MANIFEST_FILE).map_err(PackError)? else {
        return fail(format!("This is not a pack: {MANIFEST_FILE} is missing"));
    };
    let manifest: PackManifest = serde_json::from_slice(&bytes)
        .map_err(|error| PackError(format!("{MANIFEST_FILE}: {error}")))?;
    manifest.check()?;
    Ok(manifest)
}

// ----- The record of installed packs -------------------------------------------------

/// An item a pack installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct OwnedItem {
    /// The kind.
    pub kind: PackItemKind,
    /// The ID.
    pub id: String,
    /// Its fingerprint as installed, to tell whether the user changed it since.
    pub fingerprint: String,
    /// The item that had this ID before the pack replaced it, put back when the pack (or
    /// this item of it) is removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Before>,
}

/// What an item held before a pack replaced it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Before {
    /// A list entry, as a one-entry TOML list (`[[entry]]`).
    Entry(String),
    /// A file's text.
    Text(String),
    /// A file that is not text, as hexadecimal bytes.
    Hex(String),
}

impl Before {
    fn of(item: &Item) -> Self {
        match &item.content {
            Content::Entry(table) => Self::Entry(entry_text(table)),
            Content::File(file) => match file.as_text() {
                Some(text) => Self::Text(text.to_owned()),
                None => Self::Hex(file.bytes.iter().fold(String::new(), |mut out, byte| {
                    use std::fmt::Write as _;
                    let _ = write!(out, "{byte:02x}");
                    out
                })),
            },
        }
    }

    /// The item it describes, under `key`.
    fn item(&self, key: &ItemKey) -> Result<Item, PackError> {
        let broken = || {
            PackError(format!(
                "{PACKS_FILE}: the saved copy of {} is damaged",
                key.id
            ))
        };
        let content = match self {
            Self::Entry(text) => {
                let document = text.parse::<DocumentMut>().map_err(|_| broken())?;
                let table = document
                    .get("entry")
                    .and_then(TomlItem::as_array_of_tables)
                    .and_then(|list| list.get(0))
                    .ok_or_else(broken)?;
                Content::Entry(table.clone())
            }
            Self::Text(text) => Content::File(File {
                bytes: text.clone().into_bytes(),
                executable: key.kind == PackItemKind::Script,
            }),
            Self::Hex(hex) => {
                let bytes = (0..hex.len())
                    .step_by(2)
                    .map(|at| {
                        hex.get(at..at + 2)
                            .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                    })
                    .collect::<Option<Vec<u8>>>()
                    .ok_or_else(broken)?;
                Content::File(File {
                    bytes,
                    executable: key.kind == PackItemKind::Script,
                })
            }
        };
        let name = match &content {
            Content::Entry(table) => list::string(table, "name").unwrap_or(&key.id).to_owned(),
            Content::File(file) => {
                file_name_of(key.kind, &file.bytes).unwrap_or_else(|| key.id.clone())
            }
        };
        Ok(Item {
            key: key.clone(),
            name,
            content,
        })
    }
}

/// An installed pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct PackRecord {
    /// The manifest's name.
    pub name: String,
    /// The manifest's title.
    pub title: String,
    /// Where it comes from: a git URL or a folder.
    pub url: String,
    /// The branch or tag it follows; the default branch when missing.
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// The commit installed; empty for a folder.
    #[serde(default)]
    pub commit: String,
    /// When it was installed or last updated, in milliseconds since the Unix epoch.
    #[serde(default)]
    pub updated_ms: i64,
    /// Whether updates without conflicts are installed on their own.
    #[serde(default)]
    pub auto_update: bool,
    /// The items it owns.
    #[serde(default)]
    pub items: Vec<OwnedItem>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PacksFile {
    #[serde(default)]
    packs: Vec<PackRecord>,
}

/// The installed packs, from `packs.toml` in `config_dir`.
///
/// # Errors
///
/// Fails when the file exists but cannot be read.
pub fn records(config_dir: &Path) -> Result<Vec<PackRecord>, PackError> {
    match fs::read_to_string(config_dir.join(PACKS_FILE)) {
        Ok(text) => toml_edit::de::from_str::<PacksFile>(&text)
            .map(|file| file.packs)
            .map_err(|error| PackError(format!("{PACKS_FILE}: {error}"))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => fail(format!("{PACKS_FILE}: {error}")),
    }
}

fn save_records(config_dir: &Path, packs: Vec<PackRecord>) -> Result<(), PackError> {
    let path = config_dir.join(PACKS_FILE);
    if packs.is_empty() {
        return tree::remove(config_dir, PACKS_FILE).map_err(|error| PackError(error.to_string()));
    }
    let text = toml_edit::ser::to_string_pretty(&PacksFile { packs })
        .map_err(|error| PackError(error.to_string()))?;
    tree::write_atomic(&path, format!("{PACKS_HEADER}\n{text}").as_bytes(), false)
        .map_err(|error| PackError(error.to_string()))
}

// ----- Installing and updating ---------------------------------------------------------

/// What installing a pack does to one item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "kebab-case")]
pub enum PlanAction {
    /// It is new.
    Add,
    /// The pack changed it.
    Update,
    /// It is the same already.
    Unchanged,
    /// The pack no longer has it.
    Remove,
}

/// Why an item needs a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum ItemConflict {
    /// The user has an item with this ID.
    Exists,
    /// Another pack owns an item with this ID.
    OwnedBy {
        /// That pack's title.
        pack: String,
    },
    /// The user changed the item since the pack installed it.
    ChangedLocally,
}

/// One item of an install or update preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    /// The kind and ID.
    pub key: ItemKey,
    /// The name for people.
    pub name: String,
    /// What happens.
    pub action: PlanAction,
    /// Why it needs a decision: unless the user chooses to replace it, the user's item
    /// stays.
    pub conflict: Option<ItemConflict>,
    /// How the user's item would change.
    pub change: Option<FileChange>,
}

/// A preview of installing or updating a pack.
#[derive(Debug, Clone)]
pub struct InstallPlan {
    /// The pack's manifest.
    pub manifest: PackManifest,
    /// Where it comes from.
    pub url: String,
    /// The branch or tag.
    pub reference: Option<String>,
    /// The commit; empty for a folder.
    pub commit: String,
    /// Whether the pack is installed already.
    pub update: bool,
    /// The items, by kind and ID.
    pub items: Vec<PlanItem>,
    /// Problems with items that could not be read; they are left out.
    pub problems: Vec<String>,
    incoming: Vec<Item>,
}

/// Previews installing (or updating) the pack read from `files` into `config_dir`.
///
/// # Errors
///
/// Fails when the pack or the config folder cannot be read, or another pack has the same
/// name from elsewhere.
pub fn plan(
    config_dir: &Path,
    files: &dyn Files,
    url: &str,
    reference: Option<String>,
    commit: String,
) -> Result<InstallPlan, PackError> {
    let manifest = read_manifest(files)?;
    let (incoming, problems) = read_items(files)?;
    let records = records(config_dir)?;
    let existing = records.iter().find(|record| record.name == manifest.name);
    if let Some(existing) = existing
        && existing.url != url
    {
        return fail(format!(
            "A pack named \"{}\" from {} is added already; remove it first",
            manifest.name, existing.url
        ));
    }
    let (local, _) = read_items(&Folder(config_dir))?;
    let local: BTreeMap<&ItemKey, &Item> = local.iter().map(|item| (&item.key, item)).collect();
    let owner_of = |key: &ItemKey| {
        records.iter().find(|record| {
            record
                .items
                .iter()
                .any(|owned| owned.kind == key.kind && owned.id == key.id)
        })
    };
    let owned = |key: &ItemKey| {
        existing.and_then(|record| {
            record
                .items
                .iter()
                .find(|owned| owned.kind == key.kind && owned.id == key.id)
        })
    };

    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    for item in &incoming {
        seen.insert(item.key.clone());
        let mine = local.get(&item.key);
        let (action, conflict) = match (mine, owned(&item.key)) {
            (None, _) => (PlanAction::Add, None),
            (Some(mine), _) if mine.fingerprint() == item.fingerprint() => {
                (PlanAction::Unchanged, None)
            }
            (Some(mine), Some(owned)) => {
                let conflict = (mine.fingerprint() != owned.fingerprint)
                    .then_some(ItemConflict::ChangedLocally);
                (PlanAction::Update, conflict)
            }
            (Some(_), None) => {
                let conflict = match owner_of(&item.key) {
                    Some(other) => ItemConflict::OwnedBy {
                        pack: other.title.clone(),
                    },
                    None => ItemConflict::Exists,
                };
                (PlanAction::Update, Some(conflict))
            }
        };
        let change = (action != PlanAction::Unchanged)
            .then(|| item_change(&item.key, mine.map(|mine| mine.text()), Some(item.text())));
        items.push(PlanItem {
            key: item.key.clone(),
            name: item.name.clone(),
            action,
            conflict,
            change,
        });
    }
    if let Some(record) = existing {
        for owned in &record.items {
            let key = ItemKey {
                kind: owned.kind,
                id: owned.id.clone(),
            };
            if seen.contains(&key) {
                continue;
            }
            let Some(mine) = local.get(&key) else {
                continue;
            };
            let conflict =
                (mine.fingerprint() != owned.fingerprint).then_some(ItemConflict::ChangedLocally);
            items.push(PlanItem {
                change: Some(item_change(&key, Some(mine.text()), None)),
                key,
                name: mine.name.clone(),
                action: PlanAction::Remove,
                conflict,
            });
        }
    }
    items.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(InstallPlan {
        manifest,
        url: url.to_owned(),
        reference,
        commit,
        update: existing.is_some(),
        items,
        problems,
        incoming,
    })
}

fn item_change(key: &ItemKey, old: Option<String>, new: Option<String>) -> FileChange {
    let path = format!("{:?}/{}", key.kind, key.id).to_lowercase();
    let from: Tree = old
        .map(|text| (path.clone(), File::text(text)))
        .into_iter()
        .collect();
    let to: Tree = new
        .map(|text| (path.clone(), File::text(text)))
        .into_iter()
        .collect();
    diff::changes(&from, &to)
        .into_iter()
        .next()
        .unwrap_or(FileChange {
            path,
            kind: diff::FileChangeKind::Modified,
            added: 0,
            removed: 0,
            preview: None,
        })
}

/// Carries out `plan` in `config_dir`. Items with a conflict are left as the user has them
/// unless their key is in `replace`. Returns the record written.
///
/// # Errors
///
/// Fails when a file of the config folder cannot be read or written; files written before
/// stay written, so callers make a backup first.
pub fn install(
    config_dir: &Path,
    plan: &InstallPlan,
    replace: &BTreeSet<ItemKey>,
    auto_update: Option<bool>,
    now_ms: i64,
) -> Result<PackRecord, PackError> {
    let mut records = records(config_dir)?;
    let previous = records
        .iter()
        .position(|record| record.name == plan.manifest.name)
        .map(|index| records.remove(index));
    let previously_owned = |key: &ItemKey| {
        previous.as_ref().and_then(|record| {
            record
                .items
                .iter()
                .find(|owned| owned.kind == key.kind && owned.id == key.id)
        })
    };
    let (local, _) = read_items(&Folder(config_dir))?;
    let mut owned: Vec<OwnedItem> = Vec::new();
    let mut writes: Vec<Item> = Vec::new();
    let mut removals: Vec<ItemKey> = Vec::new();
    for planned in &plan.items {
        let chosen = planned.conflict.is_none() || replace.contains(&planned.key);
        let incoming = plan.incoming.iter().find(|item| item.key == planned.key);
        match (planned.action, incoming) {
            (PlanAction::Remove, _) => {
                if chosen {
                    // The item the pack replaced comes back; otherwise it goes.
                    match previously_owned(&planned.key).and_then(|owned| owned.before.as_ref()) {
                        Some(before) => writes.push(before.item(&planned.key)?),
                        None => removals.push(planned.key.clone()),
                    }
                }
            }
            (_, Some(item)) => {
                if chosen {
                    if planned.action != PlanAction::Unchanged {
                        writes.push(item.clone());
                    }
                    // What the pack replaces is kept to put back on removal: from the
                    // earlier record when the pack owned the item already, else the
                    // user's (or another pack's) item it replaces now.
                    let before = match previously_owned(&item.key) {
                        Some(earlier) => earlier.before.clone(),
                        None => local
                            .iter()
                            .find(|mine| mine.key == item.key)
                            .map(Before::of),
                    };
                    owned.push(OwnedItem {
                        kind: item.key.kind,
                        id: item.key.id.clone(),
                        fingerprint: item.fingerprint(),
                        before,
                    });
                } else if let Some(ItemConflict::ChangedLocally) = planned.conflict
                    && let Some(earlier) = previously_owned(&item.key)
                {
                    // Kept as the user changed it: still the pack's, and still changed.
                    owned.push(earlier.clone());
                }
            }
            (_, None) => {}
        }
    }
    let writes: Vec<&Item> = writes.iter().collect();
    write_items(config_dir, &writes, &removals)?;
    let record = PackRecord {
        name: plan.manifest.name.clone(),
        title: plan.manifest.title.clone(),
        url: plan.url.clone(),
        reference: plan.reference.clone(),
        commit: plan.commit.clone(),
        updated_ms: now_ms,
        auto_update: auto_update
            .or_else(|| previous.as_ref().map(|record| record.auto_update))
            .unwrap_or(true),
        items: owned,
    };
    records.push(record.clone());
    records.sort_by(|a, b| a.name.cmp(&b.name));
    save_records(config_dir, records)?;
    Ok(record)
}

/// Turns automatic updates of the pack `name` on or off.
///
/// # Errors
///
/// Fails when there is no such pack or `packs.toml` cannot be written.
pub fn set_auto_update(config_dir: &Path, name: &str, on: bool) -> Result<(), PackError> {
    let mut records = records(config_dir)?;
    let Some(record) = records.iter_mut().find(|record| record.name == name) else {
        return fail(format!("There is no pack named \"{name}\""));
    };
    record.auto_update = on;
    save_records(config_dir, records)
}

/// What removing a pack does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct RemovalPlan {
    /// Items that go.
    pub removed: Vec<ItemKey>,
    /// Items the user changed since they were installed: they stay unless asked.
    pub changed: Vec<ItemKey>,
    /// Items of `removed` and `changed` the pack had replaced: instead of going, they
    /// return to the version from before the pack.
    pub restored: Vec<ItemKey>,
}

/// Previews removing the pack `name`.
///
/// # Errors
///
/// Fails when there is no such pack or the config folder cannot be read.
pub fn removal(config_dir: &Path, name: &str) -> Result<RemovalPlan, PackError> {
    let records = records(config_dir)?;
    let Some(record) = records.iter().find(|record| record.name == name) else {
        return fail(format!("There is no pack named \"{name}\""));
    };
    let (local, _) = read_items(&Folder(config_dir))?;
    let mut plan = RemovalPlan {
        removed: Vec::new(),
        changed: Vec::new(),
        restored: Vec::new(),
    };
    for owned in &record.items {
        let key = ItemKey {
            kind: owned.kind,
            id: owned.id.clone(),
        };
        let restored = owned.before.is_some();
        match local.iter().find(|item| item.key == key) {
            None => continue,
            Some(item) if item.fingerprint() == owned.fingerprint => {
                plan.removed.push(key.clone());
            }
            Some(_) => plan.changed.push(key.clone()),
        }
        if restored {
            plan.restored.push(key);
        }
    }
    Ok(plan)
}

/// Removes the pack `name` and the items it owns; items the user changed go only with
/// `remove_changed`. An item the pack had replaced returns to the version from before the
/// pack instead of going. Returns what was removed or put back.
///
/// # Errors
///
/// Fails when there is no such pack or a file cannot be written.
pub fn remove(
    config_dir: &Path,
    name: &str,
    remove_changed: bool,
) -> Result<Vec<ItemKey>, PackError> {
    let plan = removal(config_dir, name)?;
    let mut keys = plan.removed;
    if remove_changed {
        keys.extend(plan.changed);
    }
    let records_now = records(config_dir)?;
    let record = records_now.iter().find(|record| record.name == name);
    let mut restores = Vec::new();
    let mut removals = Vec::new();
    for key in &keys {
        let before = record.and_then(|record| {
            record
                .items
                .iter()
                .find(|owned| owned.kind == key.kind && owned.id == key.id)
                .and_then(|owned| owned.before.as_ref())
        });
        match before {
            Some(before) => restores.push(before.item(key)?),
            None => removals.push(key.clone()),
        }
    }
    let restores: Vec<&Item> = restores.iter().collect();
    write_items(config_dir, &restores, &removals)?;
    let mut records = records(config_dir)?;
    records.retain(|record| record.name != name);
    save_records(config_dir, records)?;
    Ok(keys)
}

/// Writes `items` into the user's files (replacing entries and files with the same key) and
/// deletes `removals`.
fn write_items(config_dir: &Path, items: &[&Item], removals: &[ItemKey]) -> Result<(), PackError> {
    let io = |error: std::io::Error| PackError(error.to_string());
    let mut documents: BTreeMap<&'static str, DocumentMut> = BTreeMap::new();
    let mut document_of = |file: &'static str| -> Result<DocumentMut, PackError> {
        if let Some(document) = documents.get(file) {
            return Ok(document.clone());
        }
        let text = match fs::read_to_string(config_dir.join(file)) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(io(error)),
        };
        let document = text
            .parse::<DocumentMut>()
            .map_err(|error| PackError(format!("{file} has an error; fix it first: {error}")))?;
        documents.insert(file, document.clone());
        Ok(document)
    };
    let mut changed: BTreeMap<&'static str, DocumentMut> = BTreeMap::new();
    for key in removals {
        match key.kind.location() {
            Location::List {
                file,
                key: list_key,
                fallback,
            } => {
                let document = match changed.remove(file) {
                    Some(document) => document,
                    None => document_of(file)?,
                };
                let mut list = ListDocument::parse(list_key, fallback, &document.to_string())
                    .map_err(PackError)?;
                match list.remove(&key.id) {
                    Ok(()) | Err(list::ListError::NotFound(_)) => {}
                    Err(error) => return fail(format!("{file}: {error}")),
                }
                changed.insert(file, list.document().clone());
            }
            Location::Folder { folder, extension } => {
                let path = format!("{folder}/{}{}", key.id, extension.unwrap_or_default());
                if tree::is_safe_path(&path) {
                    tree::remove(config_dir, &path).map_err(io)?;
                }
            }
        }
    }
    for item in items {
        match (item.key.kind.location(), &item.content) {
            (
                Location::List {
                    file,
                    key: list_key,
                    fallback,
                },
                Content::Entry(table),
            ) => {
                let document = match changed.remove(file) {
                    Some(document) => document,
                    None => document_of(file)?,
                };
                let mut list = ListDocument::parse(list_key, fallback, &document.to_string())
                    .map_err(PackError)?;
                upsert(&mut list, list_key, file, &item.key.id, table)?;
                changed.insert(file, list.document().clone());
            }
            (Location::Folder { folder, extension }, Content::File(file)) => {
                let path = format!("{folder}/{}{}", item.key.id, extension.unwrap_or_default());
                if !tree::is_safe_path(&path) {
                    return fail(format!("{path} is not a safe path"));
                }
                tree::write_atomic(&config_dir.join(&path), &file.bytes, file.executable)
                    .map_err(io)?;
            }
            _ => {}
        }
    }
    for (file, document) in changed {
        tree::write_atomic(
            &config_dir.join(file),
            document.to_string().as_bytes(),
            false,
        )
        .map_err(io)?;
    }
    Ok(())
}

/// Replaces entry `id` of the selected list with `table`, keeping the entry's place and
/// the comments above it, or appends it.
fn upsert(
    list: &mut ListDocument,
    list_key: &str,
    file: &str,
    id: &str,
    table: &Table,
) -> Result<(), PackError> {
    let mut entry = table.clone();
    entry.decor_mut().clear();
    if entry.get("id").is_none() {
        entry.insert("id", toml_edit::value(id));
    }
    match list.table_mut(id) {
        Ok(existing) => {
            let decor = existing.decor().clone();
            *existing = entry;
            *existing.decor_mut() = decor;
            Ok(())
        }
        Err(list::ListError::NotFound(_)) => {
            let document = list.document_mut();
            if document.get(list_key).is_none() {
                document.insert(list_key, TomlItem::ArrayOfTables(ArrayOfTables::new()));
            }
            let array = document
                .get_mut(list_key)
                .and_then(TomlItem::as_array_of_tables_mut)
                .ok_or_else(|| {
                    PackError(format!(
                        "{file}: `{list_key}` is not a list; fix it by hand first"
                    ))
                })?;
            if !array.is_empty() {
                entry.decor_mut().set_prefix("\n");
            }
            array.push(entry);
            Ok(())
        }
        Err(error) => fail(format!("{file}: {error}")),
    }
}

// ----- Making packs ------------------------------------------------------------------

/// An item of the config folder, for picking what goes into a pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct LocalItem {
    /// The kind and ID.
    pub key: ItemKey,
    /// The name.
    pub name: String,
    /// The title of the pack that installed it, if one did.
    pub pack: Option<String>,
}

/// The name a workflow or theme file gives itself (`name = "…"`, `"name": "…"`), so lists
/// show it rather than the file's ID; `None` for other kinds or a file without one.
fn file_name_of(kind: PackItemKind, bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let name = match kind {
        PackItemKind::Workflow => text
            .parse::<DocumentMut>()
            .ok()?
            .get("name")?
            .as_str()?
            .to_owned(),
        PackItemKind::Theme => serde_json::from_str::<serde_json::Value>(text)
            .ok()?
            .get("name")?
            .as_str()?
            .to_owned(),
        _ => return None,
    };
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The items in the config folder that can go into a pack.
///
/// # Errors
///
/// Fails when the config folder cannot be read.
pub fn local_items(config_dir: &Path) -> Result<Vec<LocalItem>, PackError> {
    let records = records(config_dir)?;
    let (items, _) = read_items(&Folder(config_dir))?;
    Ok(items
        .into_iter()
        .map(|item| {
            let pack = records
                .iter()
                .find(|record| {
                    record
                        .items
                        .iter()
                        .any(|owned| owned.kind == item.key.kind && owned.id == item.key.id)
                })
                .map(|record| record.title.clone());
            LocalItem {
                key: item.key,
                name: item.name,
                pack,
            }
        })
        .collect())
}

/// The files of a pack with `manifest` and the `selected` items of the config folder.
///
/// # Errors
///
/// Fails when the manifest is not valid, an item is missing, or the config folder cannot be
/// read.
pub fn build(
    config_dir: &Path,
    manifest: &PackManifest,
    selected: &[ItemKey],
) -> Result<Tree, PackError> {
    manifest.check()?;
    if selected.is_empty() {
        return fail("Pick at least one item for the pack");
    }
    let (items, _) = read_items(&Folder(config_dir))?;
    let mut lists: BTreeMap<&'static str, ListDocument> = BTreeMap::new();
    let mut files = Tree::new();
    for key in selected {
        let Some(item) = items.iter().find(|item| &item.key == key) else {
            return fail(format!("There is no {:?} \"{}\"", key.kind, key.id).to_lowercase());
        };
        match (key.kind.location(), &item.content) {
            (
                Location::List {
                    file,
                    key: list_key,
                    fallback,
                },
                Content::Entry(table),
            ) => {
                let header = format!("# Part of the {} pack.\n", manifest.title);
                let list = lists
                    .entry(file)
                    .or_insert_with(|| ListDocument::new(list_key, fallback, &header));
                list.select(list_key, fallback);
                let mut entry = table.clone();
                entry.decor_mut().clear();
                if entry.get("id").is_none() {
                    entry.insert("id", toml_edit::value(key.id.as_str()));
                }
                let document = list.document_mut();
                if document.get(list_key).is_none() {
                    document.insert(list_key, TomlItem::ArrayOfTables(ArrayOfTables::new()));
                }
                if let Some(array) = document
                    .get_mut(list_key)
                    .and_then(TomlItem::as_array_of_tables_mut)
                {
                    if !array.is_empty() {
                        entry.decor_mut().set_prefix("\n");
                    }
                    array.push(entry);
                }
            }
            (Location::Folder { folder, extension }, Content::File(file)) => {
                files.insert(
                    format!("{folder}/{}{}", key.id, extension.unwrap_or_default()),
                    file.clone(),
                );
            }
            _ => {}
        }
    }
    for (file, list) in lists {
        files.insert(file.to_owned(), File::text(list.to_text()));
    }
    let mut manifest = manifest.clone();
    manifest.schema = Some(SCHEMA_URL.to_owned());
    let mut text =
        serde_json::to_string_pretty(&manifest).map_err(|error| PackError(error.to_string()))?;
    text.push('\n');
    files.insert(MANIFEST_FILE.to_owned(), File::text(text));
    Ok(files)
}

/// Writes a pack built by [`build`] into `target` (a folder, usually a git repository's),
/// replacing the pack files there and keeping everything else, such as a README. Returns
/// the paths changed.
///
/// # Errors
///
/// Fails when a file cannot be written.
pub fn write(target: &Path, files: &Tree) -> Result<Vec<String>, PackError> {
    tree::apply(target, files, PackItemKind::is_pack_path)
        .map_err(|error| PackError(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUICKLINKS: &str = "\
# My quicklinks.
[[quicklinks]]
id = \"jira\"
name = \"Jira\"
link = \"https://jira.example.com/browse/{query}\"

[[quicklinks]]
name = \"Wiki\"
link = \"https://wiki.example.com/?q={query}\"
";

    fn manifest() -> PackManifest {
        PackManifest {
            schema: None,
            name: "acme-team".into(),
            title: "Acme team".into(),
            description: "What the team uses".into(),
            author: None,
            version: None,
        }
    }

    /// A config folder with two quicklinks, a snippet, a workflow and a script; a pack
    /// made from some of them in a second folder.
    fn setup() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let author = dir.path().join("author");
        fs::create_dir_all(author.join("workflows")).expect("folder");
        fs::create_dir_all(author.join("scripts")).expect("folder");
        fs::write(author.join("quicklinks.toml"), QUICKLINKS).expect("written");
        fs::write(
            author.join("snippets.toml"),
            "[[snippets]]\nname = \"Sig\"\ntext = \"Best, Ada\"\n",
        )
        .expect("written");
        fs::write(author.join("workflows/tidy.toml"), "name = \"Tidy\"\n").expect("written");
        fs::write(author.join("scripts/deploy.sh"), "#!/bin/sh\necho hi\n").expect("written");
        let pack = dir.path().join("pack");
        (dir, author, pack)
    }

    fn key(kind: PackItemKind, id: &str) -> ItemKey {
        ItemKey {
            kind,
            id: id.into(),
        }
    }

    #[test]
    fn packs_are_built_from_chosen_items() {
        let (_dir, author, pack) = setup();
        let local = local_items(&author).expect("items");
        let keys: Vec<_> = local.iter().map(|item| item.key.clone()).collect();
        assert_eq!(
            keys,
            [
                key(PackItemKind::Quicklink, "jira"),
                key(PackItemKind::Quicklink, "wiki"),
                key(PackItemKind::Snippet, "sig"),
                key(PackItemKind::Script, "deploy.sh"),
                key(PackItemKind::Workflow, "tidy"),
            ]
        );
        // A workflow is listed by the name in its file, not its file's ID.
        assert_eq!(local[4].name, "Tidy");
        assert_eq!(
            file_name_of(
                PackItemKind::Theme,
                br#"{"id": "acme.dusk", "name": "Dusk"}"#
            )
            .as_deref(),
            Some("Dusk")
        );
        assert_eq!(file_name_of(PackItemKind::Workflow, b"name = \"\"\n"), None);
        assert_eq!(file_name_of(PackItemKind::Script, b"#!/bin/sh\n"), None);
        let files = build(
            &author,
            &manifest(),
            &[
                key(PackItemKind::Quicklink, "wiki"),
                key(PackItemKind::Workflow, "tidy"),
                key(PackItemKind::Script, "deploy.sh"),
            ],
        )
        .expect("built");
        assert_eq!(
            files.keys().collect::<Vec<_>>(),
            [
                "quicklinks.toml",
                "scripts/deploy.sh",
                MANIFEST_FILE,
                "workflows/tidy.toml"
            ]
        );
        let quicklinks = files["quicklinks.toml"].as_text().expect("text");
        assert!(quicklinks.contains("id = \"wiki\""), "{quicklinks}");
        assert!(!quicklinks.contains("jira"));
        // Writing keeps other files of the repository.
        fs::create_dir_all(&pack).expect("folder");
        fs::write(pack.join("README.md"), "# Pack").expect("written");
        fs::create_dir_all(pack.join("themes")).expect("folder");
        fs::write(pack.join("themes/old.json"), "{}").expect("written");
        let changed = write(&pack, &files).expect("written");
        assert!(changed.contains(&"themes/old.json".to_owned()));
        assert!(pack.join("README.md").exists());
        assert!(!pack.join("themes/old.json").exists());
        assert_eq!(
            read_manifest(&Folder(&pack)).expect("manifest").name,
            "acme-team"
        );
        assert!(build(&author, &manifest(), &[]).is_err());
        let mut bad = manifest();
        bad.name = "Acme Team".into();
        assert!(build(&author, &bad, &[key(PackItemKind::Quicklink, "wiki")]).is_err());
    }

    #[test]
    fn manifests_follow_the_schema() {
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../../../schemas/pack.v1.json")).expect("JSON");
        let validator = jsonschema::validator_for(&schema).expect("schema");
        let (_dir, author, _) = setup();
        let files =
            build(&author, &manifest(), &[key(PackItemKind::Snippet, "sig")]).expect("built");
        let written: serde_json::Value =
            serde_json::from_slice(&files[MANIFEST_FILE].bytes).expect("JSON");
        assert!(validator.is_valid(&written), "{written}");
        assert_eq!(written["$schema"], SCHEMA_URL);
        for bad in [
            serde_json::json!({"name": "Acme", "title": "A"}),
            serde_json::json!({"name": "acme", "title": ""}),
            serde_json::json!({"name": "acme", "title": "A", "extra": 1}),
        ] {
            assert!(!validator.is_valid(&bad), "{bad}");
            assert!(
                serde_json::from_value::<PackManifest>(bad.clone())
                    .map_or(true, |m| m.check().is_err()),
                "{bad}"
            );
        }
    }

    fn make_pack(author: &Path, pack: &Path, selected: &[ItemKey]) {
        let files = build(author, &manifest(), selected).expect("built");
        write(pack, &files).expect("written");
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one pack's life from install to removal"
    )]
    fn installs_with_conflicts_updates_and_removes_cleanly() {
        let (dir, author, pack) = setup();
        make_pack(
            &author,
            &pack,
            &[
                key(PackItemKind::Quicklink, "jira"),
                key(PackItemKind::Quicklink, "wiki"),
                key(PackItemKind::Snippet, "sig"),
            ],
        );
        // The teammate has their own Jira quicklink and a comment to keep.
        let mine = dir.path().join("mine");
        fs::create_dir_all(&mine).expect("folder");
        fs::write(
            mine.join("quicklinks.toml"),
            "# Mine.\n[[quicklinks]]\nid = \"jira\"\nname = \"My Jira\"\nlink = \"https://mine\"\n",
        )
        .expect("written");

        let first = plan(&mine, &Folder(&pack), "/packs/acme", None, String::new()).expect("plan");
        assert!(!first.update);
        let actions: Vec<_> = first
            .items
            .iter()
            .map(|item| (item.key.id.as_str(), item.action, item.conflict.clone()))
            .collect();
        assert_eq!(
            actions,
            [
                ("jira", PlanAction::Update, Some(ItemConflict::Exists)),
                ("wiki", PlanAction::Add, None),
                ("sig", PlanAction::Add, None),
            ]
        );
        // Keep my Jira link.
        let record = install(&mine, &first, &BTreeSet::new(), None, 1).expect("installed");
        assert_eq!(record.items.len(), 2);
        let text = fs::read_to_string(mine.join("quicklinks.toml")).expect("read");
        assert!(text.starts_with("# Mine.\n"), "{text}");
        assert!(text.contains("My Jira") && text.contains("wiki.example.com"));
        assert!(mine.join("snippets.toml").exists());
        assert_eq!(records(&mine).expect("records").len(), 1);

        // The author changes the wiki link and drops the snippet; the teammate changed
        // nothing, so the update applies cleanly.
        fs::write(
            author.join("quicklinks.toml"),
            QUICKLINKS.replace("wiki.example.com", "docs.example.com"),
        )
        .expect("edited");
        make_pack(
            &author,
            &pack,
            &[
                key(PackItemKind::Quicklink, "jira"),
                key(PackItemKind::Quicklink, "wiki"),
            ],
        );
        let update = plan(&mine, &Folder(&pack), "/packs/acme", None, String::new()).expect("plan");
        assert!(update.update);
        let actions: Vec<_> = update
            .items
            .iter()
            .map(|item| (item.key.id.as_str(), item.action, item.conflict.clone()))
            .collect();
        assert_eq!(
            actions,
            [
                ("jira", PlanAction::Update, Some(ItemConflict::Exists)),
                ("wiki", PlanAction::Update, None),
                ("sig", PlanAction::Remove, None),
            ]
        );
        let wiki = update
            .items
            .iter()
            .find(|item| item.key.id == "wiki")
            .expect("wiki");
        let preview = wiki
            .change
            .as_ref()
            .and_then(|change| change.preview.clone())
            .expect("preview");
        assert!(
            preview.contains("+link = \"https://docs.example.com"),
            "{preview}"
        );
        install(&mine, &update, &BTreeSet::new(), None, 2).expect("updated");
        let text = fs::read_to_string(mine.join("quicklinks.toml")).expect("read");
        assert!(text.contains("docs.example.com") && text.contains("My Jira"));
        let snippets = fs::read_to_string(mine.join("snippets.toml")).expect("read");
        assert!(!snippets.contains("Sig"));

        // The teammate edits the wiki link; the next update asks before replacing it.
        fs::write(
            mine.join("quicklinks.toml"),
            text.replace("docs.example.com", "my-docs"),
        )
        .expect("edited");
        fs::write(
            author.join("quicklinks.toml"),
            QUICKLINKS.replace("wiki.example.com", "kb.example.com"),
        )
        .expect("edited");
        make_pack(
            &author,
            &pack,
            &[
                key(PackItemKind::Quicklink, "jira"),
                key(PackItemKind::Quicklink, "wiki"),
            ],
        );
        let update = plan(&mine, &Folder(&pack), "/packs/acme", None, String::new()).expect("plan");
        let wiki = update
            .items
            .iter()
            .find(|item| item.key.id == "wiki")
            .expect("wiki");
        assert_eq!(wiki.conflict, Some(ItemConflict::ChangedLocally));
        install(&mine, &update, &BTreeSet::new(), None, 3).expect("kept");
        assert!(
            fs::read_to_string(mine.join("quicklinks.toml"))
                .expect("read")
                .contains("my-docs")
        );
        // Still owned and still changed: removing the pack keeps it unless asked.
        let removal_plan = removal(&mine, "acme-team").expect("plan");
        assert_eq!(removal_plan.changed, [key(PackItemKind::Quicklink, "wiki")]);
        assert!(removal_plan.removed.is_empty());
        let removed = remove(&mine, "acme-team", true).expect("removed");
        assert_eq!(removed, [key(PackItemKind::Quicklink, "wiki")]);
        let text = fs::read_to_string(mine.join("quicklinks.toml")).expect("read");
        assert!(text.contains("My Jira") && !text.contains("wiki"), "{text}");
        assert!(records(&mine).expect("records").is_empty());
        assert!(!mine.join(PACKS_FILE).exists());
    }

    #[test]
    fn items_owned_by_another_pack_conflict() {
        let (dir, author, pack) = setup();
        make_pack(&author, &pack, &[key(PackItemKind::Snippet, "sig")]);
        let mine = dir.path().join("mine");
        fs::create_dir_all(&mine).expect("folder");
        let first = plan(&mine, &Folder(&pack), "/packs/acme", None, String::new()).expect("plan");
        install(&mine, &first, &BTreeSet::new(), Some(false), 1).expect("installed");

        let other = dir.path().join("other");
        let mut second = manifest();
        second.name = "other".into();
        second.title = "Other".into();
        fs::write(
            author.join("snippets.toml"),
            "[[snippets]]\nname = \"Sig\"\ntext = \"Cheers\"\n",
        )
        .expect("edited");
        let files = build(&author, &second, &[key(PackItemKind::Snippet, "sig")]).expect("built");
        write(&other, &files).expect("written");
        let plan = plan(&mine, &Folder(&other), "/packs/other", None, String::new()).expect("plan");
        assert_eq!(
            plan.items[0].conflict,
            Some(ItemConflict::OwnedBy {
                pack: "Acme team".into()
            })
        );
        // A pack with the same name from elsewhere is refused.
        assert!(super::plan(&mine, &Folder(&pack), "/elsewhere", None, String::new()).is_err());
    }

    #[test]
    fn removing_a_pack_restores_the_items_it_replaced() {
        let (dir, author, pack) = setup();
        fs::create_dir_all(author.join("themes")).expect("folder");
        fs::write(author.join("themes/dusk.json"), "{\"name\": \"Pack dusk\"}").expect("written");
        make_pack(
            &author,
            &pack,
            &[
                key(PackItemKind::Quicklink, "jira"),
                key(PackItemKind::Quicklink, "wiki"),
                key(PackItemKind::Workflow, "tidy"),
                key(PackItemKind::Theme, "dusk"),
            ],
        );
        // The user has their own Jira link (with a comment), tidy workflow and dusk theme.
        let mine = dir.path().join("mine");
        fs::create_dir_all(mine.join("workflows")).expect("folder");
        fs::create_dir_all(mine.join("themes")).expect("folder");
        let my_links =
            "# Mine.\n[[quicklinks]]\nid = \"jira\"\nname = \"My Jira\"\nlink = \"https://mine\"\n";
        fs::write(mine.join("quicklinks.toml"), my_links).expect("written");
        fs::write(mine.join("workflows/tidy.toml"), "name = \"My tidy\"\n").expect("written");
        let my_theme = [0xff_u8, 0xfe, 0x00, 0x01];
        fs::write(mine.join("themes/dusk.json"), my_theme).expect("written");

        let first = plan(&mine, &Folder(&pack), "/packs/acme", None, String::new()).expect("plan");
        let replace: BTreeSet<ItemKey> = [
            key(PackItemKind::Quicklink, "jira"),
            key(PackItemKind::Workflow, "tidy"),
            key(PackItemKind::Theme, "dusk"),
        ]
        .into_iter()
        .collect();
        install(&mine, &first, &replace, None, 1).expect("installed");
        let text = fs::read_to_string(mine.join("quicklinks.toml")).expect("read");
        assert!(
            text.contains("jira.example.com") && !text.contains("My Jira"),
            "{text}"
        );
        assert!(
            fs::read_to_string(mine.join("workflows/tidy.toml"))
                .expect("read")
                .contains("Tidy")
        );
        // The record keeps what was there before, and survives a round trip and an update.
        let record = records(&mine).expect("records").remove(0);
        let before = |id: &str| {
            record
                .items
                .iter()
                .find(|owned| owned.id == id)
                .and_then(|owned| owned.before.clone())
        };
        assert!(matches!(before("jira"), Some(Before::Entry(text)) if text.contains("My Jira")));
        assert_eq!(
            before("tidy"),
            Some(Before::Text("name = \"My tidy\"\n".into()))
        );
        assert_eq!(before("dusk"), Some(Before::Hex("fffe0001".into())));
        assert_eq!(before("wiki"), None);
        let again = plan(&mine, &Folder(&pack), "/packs/acme", None, String::new()).expect("plan");
        install(&mine, &again, &BTreeSet::new(), None, 2).expect("updated");
        assert_eq!(records(&mine).expect("records")[0].items, record.items);

        // The user edits the pack's tidy workflow; removal lists what comes back.
        fs::write(mine.join("workflows/tidy.toml"), "name = \"Tidier\"\n").expect("edited");
        let removal_plan = removal(&mine, "acme-team").expect("plan");
        assert_eq!(
            removal_plan.restored,
            [
                key(PackItemKind::Quicklink, "jira"),
                key(PackItemKind::Workflow, "tidy"),
                key(PackItemKind::Theme, "dusk"),
            ]
        );
        assert_eq!(removal_plan.changed, [key(PackItemKind::Workflow, "tidy")]);
        remove(&mine, "acme-team", false).expect("removed");
        let text = fs::read_to_string(mine.join("quicklinks.toml")).expect("read");
        assert!(text.starts_with("# Mine.\n"), "{text}");
        assert!(
            text.contains("My Jira") && text.contains("https://mine"),
            "{text}"
        );
        assert!(!text.contains("wiki"), "{text}");
        // The changed workflow stays as the user made it; the theme comes back byte for byte.
        assert_eq!(
            fs::read_to_string(mine.join("workflows/tidy.toml")).expect("read"),
            "name = \"Tidier\"\n"
        );
        assert_eq!(
            fs::read(mine.join("themes/dusk.json")).expect("read"),
            my_theme
        );
        assert!(records(&mine).expect("records").is_empty());
    }

    #[test]
    fn updates_that_drop_a_replaced_item_restore_it() {
        let (dir, author, pack) = setup();
        make_pack(&author, &pack, &[key(PackItemKind::Snippet, "sig")]);
        let mine = dir.path().join("mine");
        fs::create_dir_all(&mine).expect("folder");
        fs::write(
            mine.join("snippets.toml"),
            "[[snippets]]\nname = \"Sig\"\ntext = \"Mine\"\n",
        )
        .expect("written");
        let first = plan(&mine, &Folder(&pack), "/packs/acme", None, String::new()).expect("plan");
        let replace: BTreeSet<ItemKey> = [key(PackItemKind::Snippet, "sig")].into_iter().collect();
        install(&mine, &first, &replace, None, 1).expect("installed");
        assert!(
            fs::read_to_string(mine.join("snippets.toml"))
                .expect("read")
                .contains("Best, Ada")
        );
        // The pack drops the snippet and gains a quicklink.
        make_pack(&author, &pack, &[key(PackItemKind::Quicklink, "wiki")]);
        let update = plan(&mine, &Folder(&pack), "/packs/acme", None, String::new()).expect("plan");
        install(&mine, &update, &BTreeSet::new(), None, 2).expect("updated");
        let snippets = fs::read_to_string(mine.join("snippets.toml")).expect("read");
        assert!(
            snippets.contains("Mine") && !snippets.contains("Best, Ada"),
            "{snippets}"
        );
    }
}
