//! Runs discovery against the real machine. The list may be empty (for example in a
//! container), but discovery must not fail and its output must be well-formed.

use std::collections::HashSet;

use spellbar_platform::apps::{self, IconRef};

#[test]
fn discovers_installed_apps_without_error() {
    let entries = apps::discover().expect("discover");
    let mut ids = HashSet::new();
    for entry in &entries {
        assert!(!entry.name.trim().is_empty(), "{entry:?}");
        assert!(!entry.id.as_str().is_empty(), "{entry:?}");
        assert!(
            ids.insert(entry.id.as_str().to_lowercase()),
            "duplicate id {}",
            entry.id
        );
        assert!(!entry.keywords.contains(&entry.name), "{entry:?}");
    }
    let names: Vec<String> = entries.iter().map(|e| e.name.to_lowercase()).collect();
    assert!(names.is_sorted(), "entries must be sorted by name");
}

#[test]
fn loads_icons_of_discovered_apps() {
    let entries = apps::discover().expect("discover");
    for entry in entries.iter().filter(|e| e.icon != IconRef::None).take(10) {
        // Icons may be missing, but loading must not fail for well-formed entries.
        match apps::load_icon(&entry.icon, 32) {
            Ok(Some(png)) => assert!(png.starts_with(b"\x89PNG"), "{}", entry.name),
            Ok(None) => {}
            Err(err) => panic!("{}: {err}", entry.name),
        }
    }
}

#[test]
fn rejects_zero_icon_size() {
    assert!(apps::load_icon(&IconRef::None, 0).is_err());
}
