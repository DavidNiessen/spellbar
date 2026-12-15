//! Installed applications (APP-1, APP-2): open, run as administrator, open with a launch
//! preset, reveal, copy path, quit and force quit.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

use spellbar_platform::apps::{self, AppEntry, AppKind, AppWatcher, LaunchOptions};

use crate::item::{Accessory, ActionSpec, Icon, Item, ItemId, ItemKind};
use crate::provider::{
    ActionContext, ActionError, ActionOutcome, Confirmation, Outcome, Provider, SectionKind,
    ToastStyle,
};
use crate::scope::{ScopeSpec, ScopeTarget};

/// Provider ID and item ID prefix.
pub const PROVIDER_ID: &str = "apps";

/// Action IDs of application items.
const OPEN: &str = "open";
const RUN_ELEVATED: &str = "run-as-administrator";
const REVEAL: &str = "reveal";
const COPY_PATH: &str = "copy-path";
const QUIT: &str = "quit";
const FORCE_QUIT: &str = "force-quit";
/// Prefix of the actions that open an application with a named preset.
const PRESET: &str = "preset:";

/// How the user starts one application (APP-2): the options Open uses (and so its alias and
/// hotkey), and named presets, each an "Open with …" action.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppLaunch {
    /// The options of Open.
    pub default: LaunchOptions,
    /// Named presets, in the order the user keeps them.
    pub presets: Vec<(String, LaunchOptions)>,
}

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
    /// Launch settings by app ID.
    launch: HashMap<String, AppLaunch>,
    /// The entries in the order they came, to build items again when the launch settings
    /// change.
    order: Vec<String>,
    /// App IDs that can run with administrator rights.
    elevatable: std::collections::HashSet<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            items: Arc::from(Vec::new()),
            entries: HashMap::new(),
            launch: HashMap::new(),
            order: Vec::new(),
            elevatable: std::collections::HashSet::new(),
        }
    }
}

impl State {
    fn build(
        entries: HashMap<String, AppEntry>,
        order: Vec<String>,
        launch: HashMap<String, AppLaunch>,
        elevatable: std::collections::HashSet<String>,
    ) -> Self {
        let items: Vec<Item> = order
            .iter()
            .filter_map(|id| entries.get(id))
            .map(|entry| {
                to_item(
                    entry,
                    launch.get(entry.id.as_str()),
                    elevatable.contains(entry.id.as_str()),
                )
            })
            .collect();
        Self {
            items: items.into(),
            entries,
            launch,
            order,
            elevatable,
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
        let order: Vec<String> = entries.iter().map(|e| e.id.as_str().to_owned()).collect();
        let elevatable = entries
            .iter()
            .filter(|entry| apps::can_run_elevated(entry))
            .map(|entry| entry.id.as_str().to_owned())
            .collect();
        let entries = entries
            .into_iter()
            .map(|e| (e.id.as_str().to_owned(), e))
            .collect();
        let mut state = self.state.write().unwrap_or_else(PoisonError::into_inner);
        let launch = state.launch.clone();
        *state = Arc::new(State::build(entries, order, launch, elevatable));
    }

    /// Replaces how applications start, by app ID (APP-2): Open, the alias and the hotkey use
    /// the default options, and each named preset becomes an action.
    pub fn set_launch(&self, launch: HashMap<String, AppLaunch>) {
        let mut state = self.state.write().unwrap_or_else(PoisonError::into_inner);
        if state.launch == launch {
            return;
        }
        *state = Arc::new(State::build(
            state.entries.clone(),
            state.order.clone(),
            launch,
            state.elevatable.clone(),
        ));
    }

    /// How an application starts, if the user set anything.
    pub fn launch_of(&self, app_id: &str) -> Option<AppLaunch> {
        self.state().launch.get(app_id).cloned()
    }

    /// Whether an application can be started with administrator rights here.
    pub fn can_run_elevated(&self, app_id: &str) -> bool {
        self.state().elevatable.contains(app_id)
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

fn to_item(entry: &AppEntry, launch: Option<&AppLaunch>, elevatable: bool) -> Item {
    let mut item = Item::new(ItemId::new(PROVIDER_ID, entry.id.as_str()), &entry.name)
        .with_kind(ItemKind::Application)
        .with_icon(Icon::App {
            app_id: entry.id.as_str().to_owned(),
        })
        .with_keywords(entry.keywords.iter().cloned())
        .with_action(ActionSpec::new(OPEN, "Open").with_shortcut("Enter"));
    item.subtitle.clone_from(&entry.description);
    for (name, _) in launch
        .map(|launch| launch.presets.as_slice())
        .unwrap_or_default()
    {
        item.actions.push(ActionSpec::new(
            format!("{PRESET}{name}"),
            format!("Open with “{name}”"),
        ));
    }
    let opens_elevated = launch.is_some_and(|launch| launch.default.elevated);
    if elevatable && !opens_elevated {
        item.actions.push(
            ActionSpec::new(RUN_ELEVATED, "Run as Administrator").with_shortcut("mod+shift+Enter"),
        );
    }
    // Packaged Windows apps may only have a shell name, which cannot be revealed.
    if entry.path.is_absolute() {
        item.actions
            .push(ActionSpec::new(REVEAL, reveal_title()).with_shortcut("mod+shift+f"));
        item.actions
            .push(ActionSpec::new(COPY_PATH, "Copy Path").with_shortcut("mod+shift+c"));
    }
    item.actions
        .push(ActionSpec::new(QUIT, "Quit").with_shortcut("ctrl+shift+q"));
    item.actions.push(
        ActionSpec::new(FORCE_QUIT, "Force Quit…")
            .with_shortcut("ctrl+shift+x")
            .destructive(),
    );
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

fn toast(style: ToastStyle, message: String) -> Outcome {
    ActionOutcome::Toast { style, message }.into()
}

/// Quits or force quits an application, after asking for a force quit.
fn quit(entry: &AppEntry, force: bool, context: &ActionContext) -> Result<Outcome, ActionError> {
    if !apps::is_running(entry)? {
        return Ok(toast(
            ToastStyle::Failure,
            format!("{} Is Not Running", entry.name),
        ));
    }
    if force && !context.confirmed {
        return Ok(ActionOutcome::Confirm {
            confirmation: Confirmation {
                title: format!("Force quit “{}”?", entry.name),
                message: Some("It ends at once. Unsaved work in it is lost.".into()),
                confirm_title: "Force Quit".into(),
                destructive: true,
            },
        }
        .into());
    }
    let asked = apps::quit(entry, force)?;
    Ok(if asked == 0 {
        toast(
            ToastStyle::Failure,
            format!("{} Is Not Running", entry.name),
        )
    } else if force {
        toast(ToastStyle::Success, format!("Force Quit {}", entry.name))
    } else {
        toast(ToastStyle::Success, format!("Asked {} to Quit", entry.name))
    })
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
            .with_icon(Icon::Glyph { name: "app".into() })
            .with_placeholder("Search applications…"),
        ]
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::clone(&self.state().items)
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let entry = self
            .entry(&item.id)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        let launch = self.launch_of(entry.id.as_str()).unwrap_or_default();
        let unsupported = || ActionError::Unsupported {
            item: item.id.to_string(),
            action: action_id.to_owned(),
        };
        match action_id {
            OPEN => {
                apps::launch(&entry, &launch.default)?;
                Ok(ActionOutcome::Close.into())
            }
            RUN_ELEVATED => {
                let options = LaunchOptions {
                    elevated: true,
                    ..launch.default
                };
                apps::launch(&entry, &options)?;
                Ok(ActionOutcome::Close.into())
            }
            REVEAL => {
                spellbar_platform::shell::reveal(&entry.path)?;
                Ok(ActionOutcome::Close.into())
            }
            COPY_PATH => Ok(ActionOutcome::CopyText {
                text: entry.path.display().to_string(),
            }
            .into()),
            QUIT => quit(&entry, false, context),
            FORCE_QUIT => quit(&entry, true, context),
            _ => {
                let name = action_id.strip_prefix(PRESET).ok_or_else(unsupported)?;
                let (_, options) = launch
                    .presets
                    .iter()
                    .find(|(preset, _)| preset == name)
                    .ok_or_else(unsupported)?;
                apps::launch(&entry, options)?;
                Ok(ActionOutcome::Close.into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use spellbar_platform::apps::{AppId, IconRef};

    use super::*;

    /// An absolute path, so the app can be revealed: Windows ones start with a drive.
    fn app_path(id: &str) -> PathBuf {
        let drive = if cfg!(windows) { "C:" } else { "" };
        PathBuf::from(format!("{drive}/usr/share/applications/{id}"))
    }

    fn entry(id: &str, name: &str, kind: AppKind) -> AppEntry {
        AppEntry {
            id: AppId::new(id),
            name: name.into(),
            keywords: vec!["Shell".into()],
            path: app_path(id),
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
        let expected: &[&str] =
            if apps::can_run_elevated(&entry("term.desktop", "Terminal", AppKind::DesktopEntry)) {
                &[
                    "open",
                    "run-as-administrator",
                    "reveal",
                    "copy-path",
                    "quit",
                    "force-quit",
                ]
            } else {
                &["open", "reveal", "copy-path", "quit", "force-quit"]
            };
        assert_eq!(actions, expected);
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
    fn launch_presets_become_actions() {
        let provider = ApplicationsProvider::with_entries(vec![entry(
            "term.desktop",
            "Terminal",
            AppKind::DesktopEntry,
        )]);
        let preset = LaunchOptions {
            args: vec!["--profile".into(), "work".into()],
            ..LaunchOptions::default()
        };
        provider.set_launch(HashMap::from([(
            "term.desktop".to_owned(),
            AppLaunch {
                default: LaunchOptions {
                    elevated: true,
                    ..LaunchOptions::default()
                },
                presets: vec![("Work".into(), preset.clone())],
            },
        )]));
        let item = provider.items()[0].clone();
        let actions: Vec<_> = item
            .actions
            .iter()
            .map(|a| (a.id.as_str(), a.title.as_str()))
            .collect();
        assert_eq!(actions[0], ("open", "Open"));
        assert_eq!(actions[1], ("preset:Work", "Open with “Work”"));
        // Open runs as administrator already, so it is not offered again.
        assert!(!actions.iter().any(|(id, _)| *id == "run-as-administrator"));
        assert_eq!(
            provider
                .launch_of("term.desktop")
                .map(|launch| launch.presets),
            Some(vec![("Work".to_owned(), preset)])
        );
        // An unknown preset is not an action.
        assert!(matches!(
            provider.perform(&item, "preset:Home", &ActionContext::default()),
            Err(ActionError::Unsupported { .. })
        ));
        // New entries keep the settings.
        provider.set_entries(vec![entry(
            "term.desktop",
            "Terminal",
            AppKind::DesktopEntry,
        )]);
        assert_eq!(provider.items()[0].actions[1].id, "preset:Work");
    }

    #[test]
    fn quitting_an_app_that_does_not_run_says_so() {
        let provider = ApplicationsProvider::with_entries(vec![entry(
            "no-such-app-anywhere.desktop",
            "No Such App Anywhere",
            AppKind::DesktopEntry,
        )]);
        let item = provider.items()[0].clone();
        for action in ["quit", "force-quit"] {
            let outcome = provider
                .perform(&item, action, &ActionContext::default())
                .expect("runs")
                .into_action();
            assert_eq!(
                outcome,
                Some(ActionOutcome::Toast {
                    style: ToastStyle::Failure,
                    message: "No Such App Anywhere Is Not Running".into()
                })
            );
        }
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
                text: app_path("term.desktop").display().to_string()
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
