//! The "Switch Windows" screen (WIN-2): every window of every application, searchable by
//! title and application, front most first.

use std::collections::HashSet;
use std::sync::Arc;

use spellbar_core::protocol::{
    Accessory, ActionSpec, ActionStyle, EmptyView, Icon, ListItem, ListSection, ListView,
    SearchBar, View,
};
use spellbar_core::{ActionContext, ActionError, ActionOutcome, Outcome, ViewController};
use spellbar_platform::window::{WindowId, WindowInfo};

use super::{FOCUS_RETURN_DELAY, WindowManager, failure_message, spawn};

const FOCUS: &str = "focus";
const MINIMIZE: &str = "minimize";
const CLOSE: &str = "close";
const QUIT: &str = "quit";

/// The window switcher.
pub struct WindowSwitcher {
    manager: Arc<WindowManager>,
    /// The windows of the latest rendering, to act on by row ID.
    windows: Vec<WindowInfo>,
    /// Windows asked to close (or whose app was asked to quit), hidden until the system's
    /// list no longer has them: applications take a moment, or ask to save first.
    closing: HashSet<WindowId>,
    /// Windows minimized from here, shown as minimized before the system reports it.
    minimized: HashSet<WindowId>,
}

impl std::fmt::Debug for WindowSwitcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowSwitcher")
            .field("windows", &self.windows.len())
            .finish_non_exhaustive()
    }
}

impl WindowSwitcher {
    /// A switcher over the windows `manager` sees.
    pub fn new(manager: Arc<WindowManager>) -> Self {
        Self {
            manager,
            windows: Vec::new(),
            closing: HashSet::new(),
            minimized: HashSet::new(),
        }
    }

    fn window(&self, item_id: &str) -> Result<&WindowInfo, ActionError> {
        let id: WindowId = item_id
            .parse()
            .map_err(|_| ActionError::ItemNotFound(item_id.to_owned()))?;
        self.windows
            .iter()
            .find(|window| window.id == id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))
    }

    fn row(&self, window: &WindowInfo) -> ListItem {
        let app = self.manager.host().present_app(&window.app);
        let title = if window.title.trim().is_empty() {
            app.name.clone()
        } else {
            window.title.clone()
        };
        let mut keywords = vec![app.name.clone()];
        if window.app.name != app.name {
            keywords.push(window.app.name.clone());
        }
        keywords.extend(window.other_desktop.clone());
        let mut row = ListItem::new(window.id.to_string(), title)
            .with_icon(app.icon)
            .with_keywords(keywords);
        if window.minimized || self.minimized.contains(&window.id) {
            row = row.with_accessory(Accessory::Tag {
                text: "Minimized".into(),
            });
        }
        if let Some(desktop) = &window.other_desktop {
            row = row.with_accessory(Accessory::Tag {
                text: desktop.clone(),
            });
        }
        row = row.with_accessory(Accessory::Text {
            text: app.name.clone(),
        });
        row.actions = vec![
            ActionSpec::new(FOCUS, "Switch to Window").with_shortcut("Enter"),
            ActionSpec::new(MINIMIZE, "Minimize Window").with_shortcut("mod+m"),
            destructive(ActionSpec::new(CLOSE, "Close Window").with_shortcut("mod+w")),
            destructive(ActionSpec::new(QUIT, format!("Quit {}", app.name)).with_shortcut("mod+q")),
        ];
        row
    }
}

fn destructive(mut action: ActionSpec) -> ActionSpec {
    action.style = ActionStyle::Destructive;
    action
}

impl ViewController for WindowSwitcher {
    fn title(&self) -> String {
        "Switch Windows".into()
    }

    fn render(&mut self, _query: &str) -> View {
        let (windows, empty) = match self.manager.system().windows() {
            Ok(windows) => (
                windows,
                EmptyView {
                    title: "No Windows".into(),
                    description: Some("Windows of other apps show up here.".into()),
                    icon: Icon::Glyph {
                        name: "layers".into(),
                    },
                },
            ),
            Err(error) => (
                Vec::new(),
                EmptyView {
                    title: failure_message(&error),
                    description: Some(error.to_string()),
                    icon: Icon::Glyph {
                        name: "warning".into(),
                    },
                },
            ),
        };
        // Forget closing windows once they are gone, so a reused ID shows again.
        self.closing
            .retain(|id| windows.iter().any(|window| window.id == *id));
        self.minimized.retain(|id| {
            windows
                .iter()
                .any(|window| window.id == *id && !window.minimized)
        });
        self.windows = windows
            .into_iter()
            .filter(|window| !self.closing.contains(&window.id))
            .collect();
        let items = self.windows.iter().map(|window| self.row(window)).collect();
        ListView {
            search: SearchBar {
                placeholder: Some("Search windows…".into()),
                filtering: true,
                dropdown: None,
            },
            sections: vec![ListSection { title: None, items }],
            empty: Some(empty),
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
        let window = self.window(item_id)?.clone();
        let system = Arc::clone(self.manager.system());
        match action_id {
            FOCUS => {
                let manager = Arc::clone(&self.manager);
                manager.host().hide_bar();
                spawn("window-focus", move || {
                    std::thread::sleep(FOCUS_RETURN_DELAY);
                    if let Err(error) = manager.system().focus(window.id) {
                        manager.host().show_failure(&failure_message(&error));
                    }
                });
                Ok(ActionOutcome::Close.into())
            }
            MINIMIZE => {
                system.minimize(window.id)?;
                self.minimized.insert(window.id);
                Ok(Outcome::Refresh)
            }
            CLOSE => {
                system.close(window.id)?;
                self.closing.insert(window.id);
                Ok(Outcome::Refresh)
            }
            QUIT => {
                system.quit_app(window.id)?;
                let pid = window.app.pid;
                self.closing.extend(
                    self.windows
                        .iter()
                        .filter(|other| {
                            other.id == window.id || (pid.is_some() && other.app.pid == pid)
                        })
                        .map(|other| other.id),
                );
                Ok(Outcome::Refresh)
            }
            _ => Err(ActionError::Unsupported {
                item: item_id.to_owned(),
                action: action_id.to_owned(),
            }),
        }
    }
}
