//! Installed applications (APP-1).

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

use spellbar_platform::apps::{self, AppEntry, AppKind, AppWatcher, LaunchOptions};

use crate::item::{Accessory, ActionSpec, Icon, Item, ItemId, ItemKind};
use crate::provider::{ActionContext, ActionError, ActionOutcome, Outcome, Provider, SectionKind};
use crate::scope::{ScopeSpec, ScopeTarget};

/// Provider ID and item ID prefix.
pub const PROVIDER_ID: &str = "apps";

/// Serves a snapshot of the installed applications.
///
/// The snapshot starts empty. Fill it with [`refresh`](Self::refresh) on a background thread
/// at startup and keep it current with [`watch`](Self::watch); searching never touches the
/// disk. Item IDs are `"apps:<app id>"`; icons are [`Icon::App`] with the platform app ID,
/// which the app resolves with [`entry_by_app_id`](Self::entry_by_app_id) and
/// [`apps::load_icon`].
#[derive(Debug, Default)]
pub struct ApplicationsProvider {
    state: RwLock<Arc<State>>,
}

#[derive(Debug)]
struct State {
    items: Arc<[Item]>,
    entries: HashMap<String, AppEntry>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            items: Arc::from(Vec::new()),
            entries: HashMap::new(),
        }
    }
}

impl ApplicationsProvider {
    /// A provider with no applications yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// A provider serving `entries`.
    pub fn with_entries(entries: Vec<AppEntry>) -> Self {
        let provider = Self::new();
        provider.set_entries(entries);
        provider
    }

    /// Replaces the snapshot.
    pub fn set_entries(&self, entries: Vec<AppEntry>) {
        let items: Vec<Item> = entries.iter().map(to_item).collect();
        let entries = entries
            .into_iter()
            .map(|e| (e.id.as_str().to_owned(), e))
            .collect();
        let state = Arc::new(State {
            items: items.into(),
            entries,
        });
        *self.state.write().unwrap_or_else(PoisonError::into_inner) = state;
    }

    /// Rescans the installed applications and replaces the snapshot. Blocking: run it on a
    /// background thread. Returns the number of applications.
    pub fn refresh(&self) -> Result<usize, spellbar_platform::Error> {
        let entries = apps::discover()?;
        let count = entries.len();
        self.set_entries(entries);
        Ok(count)
    }

    /// Refreshes the snapshot whenever an application folder changes, until the returned
    /// watcher is dropped. Holds only a weak reference to the provider.
    pub fn watch(self: &Arc<Self>) -> Result<AppWatcher, spellbar_platform::Error> {
        let weak = Arc::downgrade(self);
        AppWatcher::new(move |result| {
            let Some(provider) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(entries) => provider.set_entries(entries),
                Err(err) => log::warn!("rescanning applications failed: {err}"),
            }
        })
    }

    /// Number of applications in the snapshot.
    pub fn len(&self) -> usize {
        self.state().items.len()
    }

    /// True when the snapshot is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The application behind an item.
    pub fn entry(&self, item_id: &ItemId) -> Option<AppEntry> {
        (item_id.provider() == PROVIDER_ID)
            .then(|| self.entry_by_app_id(item_id.key()))
            .flatten()
    }

    /// The application with this platform app ID, for loading the icon of an [`Icon::App`].
    pub fn entry_by_app_id(&self, app_id: &str) -> Option<AppEntry> {
        self.state().entries.get(app_id).cloned()
    }

    /// Every application, sorted by name, for pickers such as "Open With".
    pub fn entries(&self) -> Vec<AppEntry> {
        let mut entries: Vec<AppEntry> = self.state().entries.values().cloned().collect();
        entries.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        entries
    }

    /// The application with the smallest app ID among those `matches` accepts, for finding
    /// the application of a window or a process.
    pub fn find_entry(&self, matches: impl Fn(&AppEntry) -> bool) -> Option<AppEntry> {
        self.state()
            .entries
            .values()
            .filter(|entry| matches(entry))
            .min_by(|a, b| a.id.cmp(&b.id))
            .cloned()
    }

    fn state(&self) -> Arc<State> {
        Arc::clone(&self.state.read().unwrap_or_else(PoisonError::into_inner))
    }
}

fn reveal_title() -> &'static str {
    if cfg!(target_os = "macos") {
        "Show in Finder"
    } else if cfg!(windows) {
        "Show in Explorer"
    } else {
        "Show in File Manager"
    }
}

fn to_item(entry: &AppEntry) -> Item {
    let mut item = Item::new(ItemId::new(PROVIDER_ID, entry.id.as_str()), &entry.name)
        .with_kind(ItemKind::Application)
        .with_icon(Icon::App {
            app_id: entry.id.as_str().to_owned(),
        })
        .with_keywords(entry.keywords.iter().cloned())
        .with_action(ActionSpec::new("open", "Open").with_shortcut("Enter"));
    item.subtitle.clone_from(&entry.description);
    // Packaged Windows apps may only have a shell name, which cannot be revealed.
    if entry.path.is_absolute() {
        item.actions
            .push(ActionSpec::new("reveal", reveal_title()).with_shortcut("mod+shift+f"));
        item.actions
            .push(ActionSpec::new("copy-path", "Copy Path").with_shortcut("mod+shift+c"));
    }
    let tag = match entry.kind {
        AppKind::Flatpak => Some("Flatpak"),
        AppKind::Snap => Some("Snap"),
        _ => None,
    };
    if let Some(tag) = tag {
        item.accessories.push(Accessory::Tag { text: tag.into() });
    }
    item
}

impl Provider for ApplicationsProvider {
    fn id(&self) -> &'static str {
        PROVIDER_ID
    }

    fn section(&self) -> SectionKind {
        SectionKind::Applications
    }

    fn scopes(&self) -> Vec<ScopeSpec> {
        vec![
            ScopeSpec::new(
                "apps",
                "Applications",
                &["a"],
                ScopeTarget::provider(PROVIDER_ID),
            )
            .with_icon(Icon::Glyph { name: "app".into() }),
        ]
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::clone(&self.state().items)
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let entry = self
            .entry(&item.id)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        match action_id {
            "open" => {
                apps::launch(&entry, &LaunchOptions::default())?;
                Ok(ActionOutcome::Close.into())
            }
            "reveal" => {
                spellbar_platform::shell::reveal(&entry.path)?;
                Ok(ActionOutcome::Close.into())
            }
            "copy-path" => Ok(ActionOutcome::CopyText {
                text: entry.path.display().to_string(),
            }
            .into()),
            _ => Err(ActionError::Unsupported {
                item: item.id.to_string(),
                action: action_id.to_owned(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use spellbar_platform::apps::{AppId, IconRef};

    use super::*;

    fn entry(id: &str, name: &str, kind: AppKind) -> AppEntry {
        AppEntry {
            id: AppId::new(id),
            name: name.into(),
            keywords: vec!["Shell".into()],
            path: PathBuf::from(format!("/usr/share/applications/{id}")),
            kind,
            description: Some("Use the command line".into()),
            icon: IconRef::None,
        }
    }

    #[test]
    fn converts_entries_to_items() {
        let provider = ApplicationsProvider::with_entries(vec![
            entry("term.desktop", "Terminal", AppKind::DesktopEntry),
            entry("org.example.Chat.desktop", "Chat", AppKind::Flatpak),
        ]);
        assert_eq!(provider.len(), 2);
        let items = provider.items();
        let term = &items[0];
        assert_eq!(term.id.as_str(), "apps:term.desktop");
        assert_eq!(term.kind, ItemKind::Application);
        assert_eq!(term.keywords, ["Shell"]);
        assert_eq!(term.subtitle.as_deref(), Some("Use the command line"));
        let actions: Vec<_> = term.actions.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(actions, ["open", "reveal", "copy-path"]);
        assert!(term.accessories.is_empty());
        assert_eq!(
            items[1].accessories,
            [Accessory::Tag {
                text: "Flatpak".into()
            }]
        );
    }

    #[test]
    fn finds_the_first_matching_entry_by_id() {
        let provider = ApplicationsProvider::with_entries(vec![
            entry("b.desktop", "Terminal", AppKind::DesktopEntry),
            entry("a.desktop", "Terminal", AppKind::DesktopEntry),
            entry("c.desktop", "Chat", AppKind::DesktopEntry),
        ]);
        let found = provider.find_entry(|entry| entry.name == "Terminal");
        assert_eq!(found.map(|entry| entry.id), Some(AppId::new("a.desktop")));
        assert_eq!(provider.find_entry(|entry| entry.name == "Mail"), None);
        let names: Vec<_> = provider
            .entries()
            .into_iter()
            .map(|entry| entry.id.to_string())
            .collect();
        assert_eq!(names, ["c.desktop", "a.desktop", "b.desktop"]);
    }

    #[test]
    fn snapshot_is_shared_until_replaced() {
        let provider = ApplicationsProvider::with_entries(vec![entry(
            "a.desktop",
            "A",
            AppKind::DesktopEntry,
        )]);
        assert!(Arc::ptr_eq(&provider.items(), &provider.items()));
        let before = provider.items();
        provider.set_entries(Vec::new());
        assert!(!Arc::ptr_eq(&before, &provider.items()));
        assert!(provider.is_empty());
    }

    #[test]
    fn copy_path_and_lookup() {
        let provider = ApplicationsProvider::with_entries(vec![entry(
            "term.desktop",
            "Terminal",
            AppKind::DesktopEntry,
        )]);
        let item = provider.items()[0].clone();
        assert_eq!(
            provider
                .perform(&item, "copy-path", &ActionContext::default())
                .expect("copy")
                .into_action(),
            Some(ActionOutcome::CopyText {
                text: "/usr/share/applications/term.desktop".into()
            })
        );
        assert!(provider.entry(&item.id).is_some());
        assert!(
            provider
                .entry(&ItemId::from("other:term.desktop"))
                .is_none()
        );
        assert!(matches!(
            provider.perform(&item, "fly", &ActionContext::default()),
            Err(ActionError::Unsupported { .. })
        ));
    }
}
