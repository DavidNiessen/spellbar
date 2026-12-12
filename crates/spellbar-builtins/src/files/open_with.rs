//! "Open With…": the applications to open a file or folder with, the default one first, then
//! those registered for its type, then every other installed application.

use std::sync::Arc;

use spellbar_core::protocol::{
    ActionSpec as Action, EmptyView, Icon, ListItem, ListSection, ListView, SearchBar, View,
};
use spellbar_core::providers::ApplicationsProvider;
use spellbar_core::{ActionContext, ActionError, ActionOutcome, Outcome, ViewController};
use spellbar_platform::apps::{self, AppEntry, FileHandlers, IconRef, OpenTarget};

use super::actions::{FileHost, Place, Target};

/// The action of each row.
const OPEN: &str = "open";

/// The applications for one file.
pub(crate) struct OpenWithView {
    host: Arc<dyn FileHost>,
    apps: Arc<ApplicationsProvider>,
    target: Target,
    /// What was typed where "Open With…" ran, learned with the choice.
    query: String,
    handlers: FileHandlers,
}

impl std::fmt::Debug for OpenWithView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenWithView")
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

impl OpenWithView {
    /// Asks the system which applications open `target`. A file that is gone fails; when the
    /// system cannot tell, every application is still offered.
    pub(crate) fn new(
        host: Arc<dyn FileHost>,
        apps: Arc<ApplicationsProvider>,
        target: Target,
        query: &str,
    ) -> Result<Self, ActionError> {
        if !target.path.exists() {
            return Err(ActionError::Failed(format!(
                "“{}” no longer exists",
                target.name()
            )));
        }
        let handlers = apps::handlers_for(&target.path, &apps.entries()).unwrap_or_else(|error| {
            log::warn!(
                "cannot tell which applications open {}: {error}",
                target.path.display()
            );
            FileHandlers::default()
        });
        Ok(Self::with_handlers(host, apps, target, query, handlers))
    }

    /// A view offering `handlers` first.
    pub(crate) fn with_handlers(
        host: Arc<dyn FileHost>,
        apps: Arc<ApplicationsProvider>,
        target: Target,
        query: &str,
        handlers: FileHandlers,
    ) -> Self {
        Self {
            host,
            apps,
            target,
            query: query.to_owned(),
            handlers,
        }
    }

    /// The default application, the suggested ones and all others, without repeats.
    fn sections(&self) -> Vec<(&'static str, Vec<AppEntry>)> {
        let default: Vec<AppEntry> = self.handlers.default.iter().cloned().collect();
        let suggested = self.handlers.suggested.clone();
        let others: Vec<AppEntry> = self
            .apps
            .entries()
            .into_iter()
            .filter(|app| {
                !default
                    .iter()
                    .chain(&suggested)
                    .any(|handler| handler.id == app.id)
            })
            .collect();
        vec![
            ("Default", default),
            ("Suggested", suggested),
            ("All Applications", others),
        ]
    }

    fn row(&self, app: &AppEntry) -> ListItem {
        ListItem::new(app.id.as_str(), app.name.clone())
            .with_icon(self.icon(app))
            .with_keywords(app.keywords.iter().cloned())
            .with_action(
                Action::new(OPEN, format!("Open with {}", app.name)).with_shortcut("Enter"),
            )
    }

    /// The application's icon: through the applications provider when search knows the
    /// application, otherwise from the entry itself.
    fn icon(&self, app: &AppEntry) -> Icon {
        if self.apps.entry_by_app_id(app.id.as_str()).is_some() {
            return Icon::App {
                app_id: app.id.to_string(),
            };
        }
        match &app.icon {
            IconRef::System(path) => Icon::File {
                path: path.to_string_lossy().into_owned(),
            },
            IconRef::File(path) => Icon::Image {
                path: path.to_string_lossy().into_owned(),
            },
            _ => Icon::Glyph { name: "app".into() },
        }
    }

    fn find(&self, id: &str) -> Option<AppEntry> {
        self.handlers
            .default
            .iter()
            .chain(&self.handlers.suggested)
            .find(|app| app.id.as_str() == id)
            .cloned()
            .or_else(|| self.apps.entry_by_app_id(id))
    }
}

impl ViewController for OpenWithView {
    fn title(&self) -> String {
        format!("Open “{}” With", self.target.name())
    }

    fn render(&mut self, _query: &str) -> View {
        let sections = self
            .sections()
            .into_iter()
            .filter(|(_, apps)| !apps.is_empty())
            .map(|(title, apps)| ListSection {
                title: Some(title.into()),
                items: apps.iter().map(|app| self.row(app)).collect(),
            })
            .collect();
        ListView {
            search: SearchBar {
                placeholder: Some("Search applications…".into()),
                filtering: true,
                dropdown: None,
            },
            sections,
            empty: Some(EmptyView {
                title: "No Applications".into(),
                description: Some("No application matches the search.".into()),
                icon: Icon::Glyph { name: "app".into() },
            }),
            show_detail: false,
            loading: false,
            selected: None,
            pagination: None,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if action_id != OPEN {
            return Err(ActionError::Unsupported {
                item: item_id.to_owned(),
                action: action_id.to_owned(),
            });
        }
        let app = self
            .find(item_id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        apps::open_with(&app, OpenTarget::Path(&self.target.path))?;
        // Root search does not learn choices made in a view.
        self.host
            .opened(&self.target.path, &self.query, Place::View);
        Ok(ActionOutcome::Close.into())
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    use spellbar_platform::apps::{AppId, AppKind};

    use super::*;
    use crate::files::FileServices;

    #[derive(Default)]
    struct Host {
        services: FileServices,
        opened: Mutex<Vec<(PathBuf, String, Place)>>,
    }

    impl FileHost for Host {
        fn services(&self) -> &FileServices {
            &self.services
        }
        fn home(&self) -> Option<&Path> {
            None
        }
        fn copy_files(&self, _paths: &[PathBuf]) -> Result<(), String> {
            Ok(())
        }
        fn opened(&self, path: &Path, query: &str, place: Place) {
            self.opened.lock().expect("not poisoned").push((
                path.to_path_buf(),
                query.to_owned(),
                place,
            ));
        }
        fn trashed(&self, _path: &Path) {}
    }

    fn app(id: &str, name: &str, path: PathBuf) -> AppEntry {
        AppEntry {
            id: AppId::new(id),
            name: name.into(),
            keywords: vec![format!("{name} keyword")],
            path,
            kind: AppKind::DesktopEntry,
            description: None,
            icon: IconRef::None,
        }
    }

    fn sections(view: &mut OpenWithView) -> Vec<(String, Vec<(String, Icon)>)> {
        let View::List(list) = view.render("") else {
            panic!("expected a list");
        };
        assert!(list.search.filtering, "the host filters the applications");
        list.sections
            .into_iter()
            .map(|section| {
                (
                    section.title.unwrap_or_default(),
                    section
                        .items
                        .into_iter()
                        .map(|item| (item.title, item.icon))
                        .collect(),
                )
            })
            .collect()
    }

    #[test]
    fn lists_default_suggested_and_all_other_applications() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("notes.txt");
        std::fs::write(&file, "x").expect("write");
        let editor = app(
            "editor.desktop",
            "Editor",
            dir.path().join("editor.desktop"),
        );
        let notes = app("notes.desktop", "Notes", dir.path().join("notes.desktop"));
        let paint = app("paint.desktop", "Paint", dir.path().join("paint.desktop"));
        let hidden = AppEntry {
            icon: IconRef::File(dir.path().join("viewer.png")),
            ..app(
                "viewer.desktop",
                "Viewer",
                dir.path().join("viewer.desktop"),
            )
        };
        let apps = Arc::new(ApplicationsProvider::with_entries(vec![
            editor.clone(),
            notes.clone(),
            paint,
        ]));
        let mut view = OpenWithView::with_handlers(
            Arc::new(Host::default()),
            apps,
            Target {
                path: file,
                is_dir: false,
            },
            "",
            FileHandlers {
                default: Some(editor),
                suggested: vec![hidden, notes],
            },
        );
        assert_eq!(view.title(), "Open “notes.txt” With");
        let app_icon = |id: &str| Icon::App { app_id: id.into() };
        assert_eq!(
            sections(&mut view),
            [
                (
                    "Default".to_owned(),
                    vec![("Editor".to_owned(), app_icon("editor.desktop"))]
                ),
                (
                    "Suggested".to_owned(),
                    vec![
                        // Not in search: its own icon.
                        (
                            "Viewer".to_owned(),
                            Icon::Image {
                                path: dir.path().join("viewer.png").display().to_string()
                            }
                        ),
                        ("Notes".to_owned(), app_icon("notes.desktop")),
                    ]
                ),
                (
                    "All Applications".to_owned(),
                    vec![("Paint".to_owned(), app_icon("paint.desktop"))]
                ),
            ]
        );
    }

    #[test]
    fn without_handlers_every_application_is_offered() {
        let dir = tempfile::tempdir().expect("tempdir");
        let apps = Arc::new(ApplicationsProvider::with_entries(vec![app(
            "a.desktop",
            "A",
            dir.path().join("a.desktop"),
        )]));
        let mut view = OpenWithView::with_handlers(
            Arc::new(Host::default()),
            apps,
            Target {
                path: dir.path().to_path_buf(),
                is_dir: true,
            },
            "",
            FileHandlers::default(),
        );
        let sections = sections(&mut view);
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].0, "All Applications");
    }

    #[test]
    fn a_missing_file_fails_before_the_view_opens() {
        let dir = tempfile::tempdir().expect("tempdir");
        let result = OpenWithView::new(
            Arc::new(Host::default()),
            Arc::new(ApplicationsProvider::new()),
            Target {
                path: dir.path().join("gone.txt"),
                is_dir: false,
            },
            "",
        );
        assert!(matches!(result, Err(ActionError::Failed(_))));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn opens_the_file_with_the_chosen_application_and_records_it() {
        use std::time::Duration;

        let dir = tempfile::tempdir().expect("tempdir");
        let out = dir.path().join("out.txt");
        let desktop = dir.path().join("recorder.desktop");
        std::fs::write(
            &desktop,
            format!(
                "[Desktop Entry]\nType=Application\nName=Recorder\n\
                 Exec=sh -c 'printf \"%%s|\" \"$@\" > {}' sh %f\n",
                out.display()
            ),
        )
        .expect("write");
        let recorder = app("recorder.desktop", "Recorder", desktop);
        let file = dir.path().join("a file.txt");
        std::fs::write(&file, "x").expect("write");
        let host = Arc::new(Host::default());
        let mut view = OpenWithView::with_handlers(
            Arc::clone(&host) as Arc<dyn FileHost>,
            Arc::new(ApplicationsProvider::new()),
            Target {
                path: file.clone(),
                is_dir: false,
            },
            "a fi",
            FileHandlers {
                default: Some(recorder),
                suggested: Vec::new(),
            },
        );
        let context = ActionContext::with_query("rec");
        assert!(matches!(
            view.perform("unknown.desktop", OPEN, &context),
            Err(ActionError::ItemNotFound(_))
        ));
        let outcome = view
            .perform("recorder.desktop", OPEN, &context)
            .expect("opened");
        assert!(matches!(outcome, Outcome::Action(ActionOutcome::Close)));
        let mut text = String::new();
        for _ in 0..100 {
            text = std::fs::read_to_string(&out).unwrap_or_default();
            if !text.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(text, format!("{}|", file.display()));
        // The query typed before "Open With…" is learned, not the one in the view.
        assert_eq!(
            *host.opened.lock().expect("not poisoned"),
            [(file, "a fi".to_owned(), Place::View)]
        );
    }
}
