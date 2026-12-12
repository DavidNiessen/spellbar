//! The file actions of FILE-2, shared by file search, recent files and previews: open, open
//! with another application, reveal, preview, copy the file, its path or its name, save it as
//! a quicklink, and move it to the trash.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use spellbar_core::protocol::ActionSpec as Action;
use spellbar_core::providers::ApplicationsProvider;
use spellbar_core::{ActionContext, ActionError, ActionOutcome, Confirmation, Outcome};

use super::open_with::OpenWithView;
use super::preview::PreviewView;
use crate::quicklinks::{QuicklinkFields, QuicklinkForm, Quicklinks};

pub(crate) const OPEN: &str = "open";
pub(crate) const OPEN_WITH: &str = "open-with";
pub(crate) const SAVE_QUICKLINK: &str = "save-quicklink";
pub(crate) const REVEAL: &str = "reveal";
pub(crate) const PREVIEW: &str = "preview";
pub(crate) const COPY_FILE: &str = "copy-file";
pub(crate) const COPY_PATH: &str = "copy-path";
pub(crate) const COPY_NAME: &str = "copy-name";
pub(crate) const TRASH: &str = "trash";

/// Where an action runs: in root search, which learns from choices itself, or in a view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Root,
    View,
}

/// Features of the app that file actions offer when it has them: "Open With…" needs the
/// installed applications, "Save as Quicklink" the quicklinks. Without one, its action is
/// left out.
#[derive(Debug, Clone, Default)]
pub struct FileServices {
    apps: Option<Arc<ApplicationsProvider>>,
    quicklinks: Option<Arc<Quicklinks>>,
}

impl FileServices {
    /// Offers "Open With…" with these applications.
    #[must_use]
    pub fn with_apps(mut self, apps: Arc<ApplicationsProvider>) -> Self {
        self.apps = Some(apps);
        self
    }

    /// Offers "Save as Quicklink", saving to these quicklinks.
    #[must_use]
    pub fn with_quicklinks(mut self, quicklinks: Arc<Quicklinks>) -> Self {
        self.quicklinks = Some(quicklinks);
        self
    }
}

/// What file actions need from the feature that lists the file.
pub(crate) trait FileHost: Send + Sync {
    /// The optional features the actions offer.
    fn services(&self) -> &FileServices;

    /// The home folder, which quicklinks to files below it refer to as `~`.
    fn home(&self) -> Option<&Path>;

    /// Puts files on the clipboard.
    fn copy_files(&self, paths: &[PathBuf]) -> Result<(), String>;

    /// The user opened `path` from `place`, having typed `query`.
    fn opened(&self, path: &Path, query: &str, place: Place);

    /// `path` went to the trash.
    fn trashed(&self, path: &Path);
}

/// A file or folder an action runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) path: PathBuf,
    pub(crate) is_dir: bool,
}

impl Target {
    pub(crate) fn name(&self) -> String {
        self.path.file_name().map_or_else(
            || self.path.to_string_lossy().into_owned(),
            |name| name.to_string_lossy().into_owned(),
        )
    }
}

/// "Show in Finder", "Show in Explorer" or "Show in File Manager".
pub(crate) fn reveal_title() -> &'static str {
    if cfg!(target_os = "macos") {
        "Show in Finder"
    } else if cfg!(windows) {
        "Show in Explorer"
    } else {
        "Show in File Manager"
    }
}

/// "Trash" or, on Windows, "Recycle Bin".
fn trash_name() -> &'static str {
    if cfg!(windows) {
        "Recycle Bin"
    } else {
        "Trash"
    }
}

/// The actions of a file or folder, in the order the action panel lists them. `preview` adds
/// the preview action, which a preview itself leaves out; `services` decide whether "Open
/// With…" and "Save as Quicklink" are offered.
pub(crate) fn actions(is_dir: bool, preview: bool, services: &FileServices) -> Vec<Action> {
    let mut actions = vec![
        Action::new(OPEN, if is_dir { "Open Folder" } else { "Open File" }).with_shortcut("Enter"),
    ];
    if services.apps.is_some() {
        actions.push(Action::new(OPEN_WITH, "Open With…").with_shortcut("mod+o"));
    }
    actions.push(Action::new(REVEAL, reveal_title()).with_shortcut("mod+shift+f"));
    if preview {
        actions.push(Action::new(PREVIEW, "Preview").with_shortcut("mod+y"));
    }
    actions.extend([
        Action::new(COPY_FILE, if is_dir { "Copy Folder" } else { "Copy File" })
            .with_shortcut("mod+alt+c"),
        Action::new(COPY_PATH, "Copy Path").with_shortcut("mod+shift+c"),
        Action::new(COPY_NAME, "Copy Name").with_shortcut("mod+shift+n"),
    ]);
    if services.quicklinks.is_some() {
        actions.push(Action::new(SAVE_QUICKLINK, "Save as Quicklink").with_shortcut("mod+shift+s"));
    }
    actions.push(
        Action::new(TRASH, format!("Move to {}", trash_name()))
            .with_shortcut("ctrl+x")
            .destructive(),
    );
    actions
}

/// The link of a quicklink to `path`: below the home folder it starts with `~/` and uses
/// `/`, so the quicklinks file works on another computer and system too. Braces that would
/// read as placeholders are escaped.
pub(crate) fn quicklink_link(path: &Path, home: Option<&Path>) -> String {
    let below_home = home.and_then(|home| path.strip_prefix(home).ok());
    let text = match below_home {
        Some(rest) => {
            let parts: Vec<String> = rest
                .components()
                .filter_map(|component| match component {
                    Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect();
            if parts.is_empty() {
                "~".to_owned()
            } else {
                format!("~/{}", parts.join("/"))
            }
        }
        None => path.to_string_lossy().into_owned(),
    };
    spellbar_placeholders::escape(&text)
}

/// Runs a file action. Moving to the trash asks first.
pub(crate) fn perform(
    host: &Arc<dyn FileHost>,
    target: &Target,
    action_id: &str,
    context: &ActionContext,
    place: Place,
) -> Result<Outcome, ActionError> {
    let outcome = match action_id {
        OPEN => {
            spellbar_platform::shell::open_path(&target.path)?;
            host.opened(&target.path, &context.query, place);
            ActionOutcome::Close
        }
        OPEN_WITH => {
            let apps = host
                .services()
                .apps
                .clone()
                .ok_or_else(|| unsupported(target, action_id))?;
            return Ok(Outcome::Push(Box::new(OpenWithView::new(
                Arc::clone(host),
                apps,
                target.clone(),
                &context.query,
            )?)));
        }
        SAVE_QUICKLINK => {
            let quicklinks = host
                .services()
                .quicklinks
                .clone()
                .ok_or_else(|| unsupported(target, action_id))?;
            let fields = QuicklinkFields {
                name: target.name(),
                link: quicklink_link(&target.path, host.home()),
                ..QuicklinkFields::default()
            };
            return Ok(Outcome::Push(Box::new(QuicklinkForm::create(
                quicklinks, fields,
            ))));
        }
        REVEAL => {
            spellbar_platform::shell::reveal(&target.path)?;
            ActionOutcome::Close
        }
        PREVIEW => {
            return Ok(Outcome::Push(Box::new(PreviewView::new(
                Arc::clone(host),
                target.clone(),
            ))));
        }
        COPY_FILE => {
            host.copy_files(std::slice::from_ref(&target.path))
                .map_err(ActionError::Failed)?;
            ActionOutcome::Hud {
                message: if target.is_dir {
                    "Folder Copied".into()
                } else {
                    "File Copied".into()
                },
            }
        }
        COPY_PATH => ActionOutcome::CopyText {
            text: target.path.to_string_lossy().into_owned(),
        },
        COPY_NAME => ActionOutcome::CopyText {
            text: target.name(),
        },
        TRASH => {
            if !context.confirmed {
                return Ok(ActionOutcome::Confirm {
                    confirmation: Confirmation {
                        title: format!("Move “{}” to the {}?", target.name(), trash_name()),
                        message: Some(format!(
                            "You can put it back from the {} until it is emptied.",
                            trash_name()
                        )),
                        confirm_title: format!("Move to {}", trash_name()),
                        destructive: true,
                    },
                }
                .into());
            }
            spellbar_platform::system::move_to_trash(&target.path)?;
            host.trashed(&target.path);
            ActionOutcome::Hud {
                message: format!("Moved to {}", trash_name()),
            }
        }
        _ => return Err(unsupported(target, action_id)),
    };
    Ok(outcome.into())
}

fn unsupported(target: &Target, action_id: &str) -> ActionError {
    ActionError::Unsupported {
        item: target.path.to_string_lossy().into_owned(),
        action: action_id.to_owned(),
    }
}
