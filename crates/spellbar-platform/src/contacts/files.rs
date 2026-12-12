//! Contacts from `.vcf` files below folders: exports, and the address books sync tools such as
//! vdirsyncer keep on disk (one file per contact).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use super::{Access, Contact, ContactStore, vcard};
use crate::pim::files_below;
use crate::{Error, Result};

/// What a file held when it was last read, kept until it changes.
#[derive(Debug)]
struct Cached {
    modified: Option<SystemTime>,
    len: u64,
    contacts: Vec<Contact>,
}

/// The vCard files below some folders.
#[derive(Debug)]
pub struct VcardFolders {
    folders: Vec<PathBuf>,
    cache: Mutex<HashMap<PathBuf, Cached>>,
}

impl VcardFolders {
    /// The `.vcf` files in and below `folders` (files may be named too).
    pub fn new(folders: Vec<PathBuf>) -> Self {
        Self {
            folders,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// The folders read.
    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    fn read_file(&self, path: &Path) -> Option<Vec<Contact>> {
        let metadata = std::fs::metadata(path).ok()?;
        let modified = metadata.modified().ok();
        {
            let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(cached) = cache.get(path)
                && cached.modified == modified
                && cached.len == metadata.len()
            {
                return Some(cached.contacts.clone());
            }
        }
        let bytes = std::fs::read(path)
            .inspect_err(|error| log::debug!("cannot read {}: {error}", path.display()))
            .ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let mut contacts = vcard::parse(&text);
        for (at, contact) in contacts.iter_mut().enumerate() {
            contact.file = Some(path.to_path_buf());
            if contact.id.is_empty() {
                contact.id = format!("{}#{at}", path.display());
            }
        }
        self.cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                path.to_path_buf(),
                Cached {
                    modified,
                    len: metadata.len(),
                    contacts: contacts.clone(),
                },
            );
        Some(contacts)
    }
}

impl ContactStore for VcardFolders {
    fn name(&self) -> String {
        "vCard Files".into()
    }

    fn access(&self) -> Access {
        Access::Granted
    }

    fn contacts(&self) -> Result<Vec<Contact>> {
        let files = files_below(&self.folders, "vcf");
        let mut contacts = Vec::new();
        for file in &files {
            if let Some(read) = self.read_file(file) {
                contacts.extend(read);
            }
        }
        // Files that are gone are forgotten.
        self.cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|path, _| files.binary_search(path).is_ok());
        Ok(contacts)
    }

    fn open(&self, contact: &Contact) -> Result<()> {
        match &contact.file {
            Some(file) => crate::shell::open_path(file),
            None => Err(Error::unsupported("opening a contact without its file")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_card_below_the_folders_and_follows_changes() {
        let root = tempfile::tempdir().expect("temp dir");
        let book = root.path().join("contacts/personal");
        std::fs::create_dir_all(&book).expect("folder");
        std::fs::write(
            book.join("a.vcf"),
            "BEGIN:VCARD\nVERSION:3.0\nFN:Ada\nUID:a\nEND:VCARD\n",
        )
        .expect("card");
        std::fs::write(
            root.path().join("export.vcf"),
            "BEGIN:VCARD\nVERSION:3.0\nFN:Bob\nEND:VCARD\nBEGIN:VCARD\nVERSION:3.0\nFN:Cy\nEND:VCARD\n",
        )
        .expect("cards");
        let store = VcardFolders::new(vec![root.path().to_path_buf()]);
        let mut names: Vec<_> = store
            .contacts()
            .expect("read")
            .into_iter()
            .map(|contact| (contact.name, contact.id))
            .collect();
        names.sort();
        let export = root.path().join("export.vcf").display().to_string();
        assert_eq!(
            names,
            vec![
                ("Ada".to_owned(), "a".to_owned()),
                ("Bob".to_owned(), format!("{export}#0")),
                ("Cy".to_owned(), format!("{export}#1")),
            ]
        );

        std::fs::remove_file(root.path().join("export.vcf")).expect("remove");
        std::fs::write(
            book.join("a.vcf"),
            "BEGIN:VCARD\nVERSION:3.0\nFN:Ada Lovelace\nUID:a\nEND:VCARD\n",
        )
        .expect("card");
        let contacts = store.contacts().expect("read");
        assert_eq!(contacts.len(), 1);
        assert_eq!(contacts[0].name, "Ada Lovelace");
        assert_eq!(
            contacts[0].file.as_deref(),
            Some(book.join("a.vcf").as_path())
        );
    }
}
