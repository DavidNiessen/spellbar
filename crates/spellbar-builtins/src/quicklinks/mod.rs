//! Quicklinks (LINK-1): saved URLs, file paths and app links with `{argument}` templates,
//! opened from search with the default application or one the user picked.
//!
//! The quicklinks live in a TOML file the user may also edit by hand ([`file`]), kept in
//! memory by a [`QuicklinkStore`]. Each quicklink is an item in root search that asks for its
//! arguments inline (or in a form when there are more than three); the commands "Search
//! Quicklinks", "Create Quicklink", "Browse Quicklink Presets" and "Open Quicklinks File"
//! manage them. How a link is read is described in [`link`].

pub mod file;
mod form;
pub(crate) mod link;
pub mod presets;
mod view;

use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use spellbar_config::{ConfigStore, SaveError};
use spellbar_core::protocol::{ActionSpec as Action, Icon};
use spellbar_core::providers::{ApplicationsProvider, Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Confirmation, Item, ItemKind, Outcome, Provider,
    SectionKind, ToastStyle,
};
use spellbar_placeholders::{Arguments, Template};
use spellbar_platform::apps::{self, AppEntry, OpenTarget};

use crate::arguments::{ArgumentsForm, answers, inline_arguments, needs_form};
use crate::placeholders::PlaceholderSources;

pub use file::{EditError, Problem, Quicklink, QuicklinkFields, QuicklinkFile};
pub use form::{LINK_HELP, QuicklinkForm};
use link::{LinkKind, Target};
pub use presets::{Group, PRESETS, Preset};
pub use view::{PresetsView, QuicklinksView};

/// The user's quicklinks, in step with the quicklinks file.
pub type QuicklinkStore = ConfigStore<QuicklinkFile>;

/// Why a change could not be saved.
pub type StoreError = SaveError<EditError>;

/// Provider ID; quicklink items are `quicklinks:<quicklink id>`.
const PROVIDER: &str = "quicklinks";

const OPEN: &str = "open";
const COPY: &str = "copy";
const EDIT: &str = "edit";
const DELETE: &str = "delete";

/// How long to wait after hiding the bar before reading the selection, so the previously
/// focused application is in front again.
const FOCUS_RETURN_DELAY: Duration = Duration::from_millis(120);

/// What quicklinks need from the app.
pub trait QuicklinkHost: Send + Sync {
    /// Hides the bar, returning focus to the application that was in front.
    fn hide_bar(&self);
    /// Shows `message` in the HUD as a failure.
    fn show_failure(&self, message: &str);
    /// The text selected in the frontmost application. Blocks; call with the bar hidden.
    fn selection(&self) -> Option<String>;
    /// Opens `target` with `app`, or with its default application when `app` is `None`.
    ///
    /// # Errors
    ///
    /// A message for the user when it cannot be opened.
    fn open(&self, target: OpenTarget<'_>, app: Option<&AppEntry>) -> Result<(), String> {
        let opened = match (app, target) {
            (Some(app), target) => apps::open_with(app, target),
            (None, OpenTarget::Url(url)) => spellbar_platform::shell::open_url(url),
            (None, OpenTarget::Path(path)) => spellbar_platform::shell::open_path(path),
        };
        opened.map_err(|error| error.to_string())
    }
}

/// Everything quicklink commands share.
pub struct Quicklinks {
    store: Arc<QuicklinkStore>,
    host: Arc<dyn QuicklinkHost>,
    sources: PlaceholderSources,
    apps: Arc<ApplicationsProvider>,
    home: Option<PathBuf>,
    items: RwLock<(usize, Arc<[Item]>)>,
}

impl std::fmt::Debug for Quicklinks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Quicklinks")
            .field("store", &self.store)
            .finish_non_exhaustive()
    }
}

impl Quicklinks {
    /// Quicklink commands over `store`. `sources` fill in placeholders; `apps` are the
    /// applications a quicklink can be opened with.
    pub fn new(
        store: Arc<QuicklinkStore>,
        host: Arc<dyn QuicklinkHost>,
        sources: PlaceholderSources,
        apps: Arc<ApplicationsProvider>,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            host,
            sources,
            apps,
            home: std::env::home_dir(),
            items: RwLock::new((0, Arc::from([]))),
        })
    }

    /// The store.
    pub fn store(&self) -> &Arc<QuicklinkStore> {
        &self.store
    }

    /// The quicklink with this identifier.
    pub fn get(&self, id: &str) -> Option<Quicklink> {
        self.store.entries().iter().find(|q| q.id == id).cloned()
    }

    /// What is wrong with the file: an error that keeps it from being read at all, or
    /// problems with single entries.
    pub fn problems(&self) -> Vec<Problem> {
        match self.store.error() {
            Some(error) => vec![Problem::file(error)],
            None => self.store.read(|file| file.problems().to_vec()),
        }
    }

    pub(crate) fn apps(&self) -> &Arc<ApplicationsProvider> {
        &self.apps
    }

    /// The name of the application a quicklink opens with, `None` for the default one.
    pub(crate) fn app_name(&self, quicklink: &Quicklink) -> Option<String> {
        let id = quicklink.open_with.as_deref()?;
        Some(
            self.apps
                .entry_by_app_id(id)
                .map_or_else(|| id.to_owned(), |app| app.name),
        )
    }

    /// Fills in the link's placeholders and decides where it leads. Reads the selection
    /// through the host; call with the bar hidden when the link uses it.
    fn resolve(&self, quicklink: &Quicklink, arguments: &Arguments) -> Result<Target, String> {
        let selection = || self.host.selection();
        link::resolve(
            &quicklink.link,
            &self.sources.context(&selection),
            arguments,
            self.home.as_deref(),
        )
    }

    /// Opens a resolved link with the quicklink's application, or the default one.
    fn open_target(&self, quicklink: &Quicklink, target: &Target) -> Result<(), String> {
        let app = match &quicklink.open_with {
            Some(app_id) => Some(self.apps.entry_by_app_id(app_id).ok_or_else(|| {
                format!(
                    "The application “{app_id}” that “{}” opens with is not installed",
                    quicklink.name
                )
            })?),
            None => None,
        };
        let target = match target {
            Target::Url(url) => OpenTarget::Url(url),
            Target::Path(path) => OpenTarget::Path(path),
        };
        self.host.open(target, app.as_ref())
    }

    /// Opens a quicklink with `arguments`. Fails right away, with the bar still open, when the
    /// link cannot be filled in or opened; links that read the selection are filled in after
    /// the bar hides, and their failures show in the HUD.
    fn open(
        self: &Arc<Self>,
        quicklink: &Quicklink,
        arguments: Arguments,
    ) -> Result<Outcome, ActionError> {
        if !Template::parse(&quicklink.link).needs().selection {
            let target = self
                .resolve(quicklink, &arguments)
                .map_err(ActionError::Failed)?;
            self.open_target(quicklink, &target)
                .map_err(ActionError::Failed)?;
            return Ok(ActionOutcome::Close.into());
        }
        self.host.hide_bar();
        let quicklinks = Arc::clone(self);
        let quicklink = quicklink.clone();
        let spawned = std::thread::Builder::new()
            .name("quicklink-open".into())
            .spawn(move || {
                std::thread::sleep(FOCUS_RETURN_DELAY);
                let opened = quicklinks
                    .resolve(&quicklink, &arguments)
                    .and_then(|target| quicklinks.open_target(&quicklink, &target));
                if let Err(error) = opened {
                    quicklinks.host.show_failure(&error);
                }
            });
        if let Err(error) = spawned {
            return Err(ActionError::Failed(format!(
                "Could not open the quicklink: {error}"
            )));
        }
        Ok(ActionOutcome::Close.into())
    }

    /// Opens the quicklink named `name` (case ignored) with `values` for its arguments, in
    /// order, without the bar: for the AI's “Open Quicklink” tool. Links that read the
    /// selection are refused, since the selection would be whatever is in front. Answers
    /// where the link led.
    ///
    /// # Errors
    ///
    /// When there is no such quicklink, it reads the selection, or it cannot be opened.
    pub fn open_named(&self, name: &str, values: &[String]) -> Result<String, String> {
        let quicklink = self
            .store
            .entries()
            .iter()
            .find(|quicklink| quicklink.name.eq_ignore_ascii_case(name.trim()))
            .cloned()
            .ok_or_else(|| format!("There is no quicklink named “{name}”."))?;
        let template = Template::parse(&quicklink.link);
        if template.needs().selection {
            return Err(format!(
                "“{}” uses the selected text, so it opens only from the bar.",
                quicklink.name
            ));
        }
        let target = self.resolve(&quicklink, &answers(&template.arguments(), values))?;
        self.open_target(&quicklink, &target)?;
        Ok(format!("Opened {}.", target.to_text()))
    }

    /// A form that asks for the arguments of `quicklink`, then opens it.
    fn arguments_form(self: &Arc<Self>, quicklink: &Quicklink) -> ArgumentsForm {
        let quicklinks = Arc::clone(self);
        let specs = Template::parse(&quicklink.link).arguments();
        let target = quicklink.clone();
        ArgumentsForm::new(
            quicklink.name.clone(),
            "Open Quicklink",
            specs,
            move |arguments| quicklinks.open(&target, arguments),
        )
    }

    /// Runs `action` on a quicklink: open, copy, edit or delete. `values` are the answers to
    /// its arguments, in the order of [`Template::arguments`].
    pub(crate) fn perform(
        self: &Arc<Self>,
        quicklink: &Quicklink,
        action: &str,
        values: &[String],
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        match action {
            OPEN => {
                let specs = Template::parse(&quicklink.link).arguments();
                if needs_form(&specs, values) {
                    return Ok(Outcome::Push(Box::new(self.arguments_form(quicklink))));
                }
                self.open(quicklink, answers(&specs, values))
            }
            COPY => {
                let specs = Template::parse(&quicklink.link).arguments();
                // The selection would be read with the bar in front; copy the link as written.
                let text = if Template::parse(&quicklink.link).needs().selection {
                    quicklink.link.clone()
                } else {
                    self.resolve(quicklink, &answers(&specs, values))
                        .map_err(ActionError::Failed)?
                        .to_text()
                };
                Ok(ActionOutcome::CopyText { text }.into())
            }
            EDIT => Ok(Outcome::Push(Box::new(QuicklinkForm::edit(
                Arc::clone(self),
                quicklink,
            )))),
            DELETE => {
                if !context.confirmed {
                    return Ok(ActionOutcome::Confirm {
                        confirmation: Confirmation {
                            title: format!("Delete “{}”?", quicklink.name),
                            message: Some(
                                "The quicklink is removed from the quicklinks file.".into(),
                            ),
                            confirm_title: "Delete Quicklink".into(),
                            destructive: true,
                        },
                    }
                    .into());
                }
                self.store
                    .edit(|file| file.remove(&quicklink.id))
                    .map_err(|error| ActionError::Failed(error.to_string()))?;
                Ok(ActionOutcome::Toast {
                    style: ToastStyle::Success,
                    message: format!("Deleted “{}”", quicklink.name),
                }
                .into())
            }
            other => Err(ActionError::Unsupported {
                item: quicklink.id.clone(),
                action: other.to_owned(),
            }),
        }
    }

    /// The icon of a quicklink: its own emoji, the app it opens with, the file it points to,
    /// or a glyph for the kind of link.
    pub(crate) fn icon(&self, quicklink: &Quicklink) -> Icon {
        if let Some(emoji) = &quicklink.icon {
            return Icon::Emoji {
                emoji: emoji.clone(),
            };
        }
        if let Some(app_id) = &quicklink.open_with {
            return Icon::App {
                app_id: app_id.clone(),
            };
        }
        if let Some(path) = link::fixed_path(&quicklink.link, self.home.as_deref()) {
            return Icon::File {
                path: path.display().to_string(),
            };
        }
        let glyph = match LinkKind::of(&quicklink.link) {
            LinkKind::Web => "globe",
            LinkKind::Mail => "mail",
            LinkKind::Path => "folder",
            LinkKind::App | LinkKind::Unknown => "link",
        };
        Icon::Glyph { name: glyph.into() }
    }

    /// The root search items, rebuilt when the quicklinks change.
    fn items(&self) -> Arc<[Item]> {
        let quicklinks = self.store.entries();
        let key = Arc::as_ptr(&quicklinks).cast::<()>() as usize;
        {
            let cached = self.items.read().unwrap_or_else(PoisonError::into_inner);
            if cached.0 == key {
                return Arc::clone(&cached.1);
            }
        }
        let items: Arc<[Item]> = quicklinks.iter().map(|q| self.item(q)).collect();
        *self.items.write().unwrap_or_else(PoisonError::into_inner) = (key, Arc::clone(&items));
        items
    }

    fn item(&self, quicklink: &Quicklink) -> Item {
        let mut item = Item::new(
            format!("{PROVIDER}:{}", quicklink.id),
            quicklink.name.clone(),
        );
        item.kind = ItemKind::Quicklink;
        item.icon = self.icon(quicklink);
        item.subtitle = Some(Template::parse(&quicklink.link).summary());
        if let Some(host) = web_host(&quicklink.link) {
            item.keywords.push(host);
        }
        item.actions = row_actions(self.app_name(quicklink).as_deref());
        item.arguments = inline_arguments(&Template::parse(&quicklink.link).arguments());
        item.payload = Some(Arc::from(quicklink.id.as_str()));
        item
    }
}

/// The host name of a web link without `www.`, so searching for a site finds its links.
fn web_host(link: &str) -> Option<String> {
    if LinkKind::of(link) != LinkKind::Web {
        return None;
    }
    let rest = link.split_once("://")?.1;
    let host = rest.split(['/', '?', '#', '{']).next()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    (!host.is_empty()).then(|| host.to_owned())
}

/// The actions of a quicklink, in search and in "Search Quicklinks".
fn row_actions(app: Option<&str>) -> Vec<Action> {
    let open = app.map_or_else(
        || "Open Quicklink".to_owned(),
        |app| format!("Open in {app}"),
    );
    vec![
        Action::new(OPEN, open).with_shortcut("Enter"),
        Action::new(COPY, "Copy Link").with_shortcut("mod+shift+c"),
        Action::new(EDIT, "Edit Quicklink").with_shortcut("mod+e"),
        Action::new(DELETE, "Delete Quicklink")
            .with_shortcut("ctrl+x")
            .destructive(),
    ]
}

/// Quicklinks as root search items.
#[derive(Debug)]
pub struct QuicklinksProvider(Arc<Quicklinks>);

impl QuicklinksProvider {
    /// Items for `quicklinks`.
    pub fn new(quicklinks: &Arc<Quicklinks>) -> Self {
        Self(Arc::clone(quicklinks))
    }
}

impl Provider for QuicklinksProvider {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Quicklinks
    }

    fn scopes(&self) -> Vec<spellbar_core::ScopeSpec> {
        vec![
            spellbar_core::ScopeSpec::new(
                "quicklinks",
                "Quicklinks",
                &["q"],
                spellbar_core::ScopeTarget::provider(PROVIDER),
            )
            .with_icon(Icon::Glyph {
                name: "link".into(),
            })
            .with_placeholder("Search quicklinks…"),
        ]
    }

    fn items(&self) -> Arc<[Item]> {
        self.0.items()
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let id = item.payload.as_deref().unwrap_or_default();
        let quicklink = self
            .0
            .get(id)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        self.0
            .perform(&quicklink, action_id, &context.arguments, context)
    }
}

/// The quicklink commands: Search, Create, Browse Presets and Open File.
pub fn commands(quicklinks: &Arc<Quicklinks>) -> CommandsProvider {
    let search = Arc::clone(quicklinks);
    let create = Arc::clone(quicklinks);
    let presets = Arc::clone(quicklinks);
    let open = Arc::clone(quicklinks);
    let commands = vec![
        Command::new(
            "search",
            "Search Quicklinks",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(QuicklinksView::new(Arc::clone(
                    &search,
                )))))
            },
        )
        .with_subtitle("Find, open and edit your quicklinks")
        .with_icon(Icon::Glyph {
            name: "link".into(),
        })
        .with_keywords(&["quicklinks", "links", "bookmarks", "urls"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter")),
        Command::new(
            "create",
            "Create Quicklink",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(QuicklinkForm::create(
                    Arc::clone(&create),
                    QuicklinkFields::default(),
                ))))
            },
        )
        .with_subtitle("Save a URL, path or search to open from here")
        .with_icon(Icon::Glyph {
            name: "plus".into(),
        })
        .with_keywords(&["quicklink", "new", "add", "link", "bookmark", "url"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter")),
        Command::new(
            "presets",
            "Browse Quicklink Presets",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(PresetsView::new(Arc::clone(
                    &presets,
                )))))
            },
        )
        .with_subtitle("Add search engines and sites in one step")
        .with_icon(Icon::Glyph {
            name: "search".into(),
        })
        .with_keywords(&["quicklinks", "search engines", "presets", "sites", "add"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter")),
        Command::new(
            "open-file",
            "Open Quicklinks File",
            move |_: &str, _: &ActionContext| {
                spellbar_platform::shell::open_path(open.store.path())
                    .map_err(|error| ActionError::Failed(error.to_string()))?;
                Ok(ActionOutcome::Close.into())
            },
        )
        .with_subtitle("Edit quicklinks by hand")
        .with_icon(Icon::Glyph {
            name: "file-code".into(),
        })
        .with_keywords(&["quicklinks", "toml", "config"]),
    ];
    CommandsProvider::new("quicklink-commands", SectionKind::Commands, commands)
}

#[cfg(test)]
mod tests;
