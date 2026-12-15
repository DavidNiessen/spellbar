//! Bar commands for the look: Change Theme, a list of the installed themes that shows the
//! selected one in the bar while the selection moves, and Toggle Light and Dark.
//!
//! The preview changes nothing on disk: the bar paints the theme it is told about with
//! [`ThemePreview`] until it is told `None` (the list closed without a choice) or the settings
//! name the previewed theme (it was chosen).

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use spellbar_builtins::general::{SettingChange, Theme};
use spellbar_core::protocol::{EmptyView, ListItem, ListSection, ListView, SearchBar};
use spellbar_core::providers::Command;
use spellbar_core::{
    Accessory, ActionContext, ActionError, ActionOutcome, ActionSpec, Icon, Outcome, ViewController,
};
use tauri::{AppHandle, Manager};
use tauri_specta::Event as _;

use crate::state::AppState;
use crate::themes::{ThemeOrigin, ThemesRuntime};

/// The bar shows theme `theme_id` for a moment, or the one the settings name again for
/// `None`.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct ThemePreview {
    /// The theme to show; `None` ends the preview.
    pub theme_id: Option<String>,
}

/// The themes that ship with the app, in the order the gallery shows them.
const BUILTIN_THEMES: [&str; 6] = [
    include_str!("../../../../packages/ui/src/theme/builtin/default.json"),
    include_str!("../../../../packages/ui/src/theme/builtin/high-contrast.json"),
    include_str!("../../../../themes/spellbar.paper/theme.json"),
    include_str!("../../../../themes/spellbar.grove/theme.json"),
    include_str!("../../../../themes/spellbar.ember/theme.json"),
    include_str!("../../../../themes/spellbar.midnight/theme.json"),
];

/// Uses the selected theme.
const USE: &str = "use";

/// A theme the list offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeEntry {
    /// Its ID.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Where it comes from: "Built In", "Installed" or "My Themes".
    pub source: &'static str,
}

/// The ID and name of the theme in `text`, if it is a theme file.
fn id_and_name(text: &str) -> Option<(String, String)> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let id = value.get("id")?.as_str()?.to_owned();
    let name = value
        .get("name")
        .and_then(serde_json::Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .map_or_else(|| id.clone(), str::to_owned);
    Some((id, name))
}

/// The built-in themes, then the user's and the installed ones that can be used, each ID once
/// (a file of the user's takes the place of a built-in theme with its ID only in the
/// gallery's editor, so the list keeps the built-in one).
pub fn theme_entries(files: &[crate::themes::ThemeFileState]) -> Vec<ThemeEntry> {
    let mut entries: Vec<ThemeEntry> = BUILTIN_THEMES
        .iter()
        .filter_map(|text| id_and_name(text))
        .map(|(id, name)| ThemeEntry {
            id,
            name,
            source: "Built In",
        })
        .collect();
    for file in files.iter().filter(|file| file.problems.is_empty()) {
        let Some((id, name)) = id_and_name(&file.text) else {
            continue;
        };
        if entries.iter().any(|entry| entry.id == id) {
            continue;
        }
        entries.push(ThemeEntry {
            id,
            name,
            source: match file.origin {
                ThemeOrigin::User => "My Themes",
                ThemeOrigin::Installed => "Installed",
            },
        });
    }
    entries
}

/// Light for dark and dark for light; from "system", the opposite of what the system shows.
pub fn toggled(current: Theme, system_dark: bool) -> Theme {
    match current {
        Theme::Dark => Theme::Light,
        Theme::System if system_dark => Theme::Light,
        Theme::Light | Theme::System => Theme::Dark,
    }
}

/// What the list does to the app: shows a theme for a moment, or uses one.
pub trait ThemeHost: Send + Sync {
    /// Shows `id` in the bar until `None`.
    fn preview(&self, id: Option<&str>);
    /// Makes `id` the theme.
    fn choose(&self, id: &str) -> Result<(), String>;
}

/// The installed themes; the selected one shows in the bar while the selection moves.
pub struct ThemeView {
    themes: Vec<ThemeEntry>,
    current: String,
    host: Arc<dyn ThemeHost>,
    /// The theme shown for the selection, if it is not the current one.
    previewing: Option<String>,
}

impl fmt::Debug for ThemeView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ThemeView")
            .field("themes", &self.themes.len())
            .field("current", &self.current)
            .field("previewing", &self.previewing)
            .finish_non_exhaustive()
    }
}

impl ThemeView {
    /// The list of `themes`, `current` marked, telling `host` what to show and use.
    pub fn new(themes: Vec<ThemeEntry>, current: String, host: Arc<dyn ThemeHost>) -> Self {
        Self {
            themes,
            current,
            host,
            previewing: None,
        }
    }
}

impl Drop for ThemeView {
    fn drop(&mut self) {
        // Closed without a choice: the bar shows the theme in use again.
        if self.previewing.take().is_some() {
            self.host.preview(None);
        }
    }
}

impl ViewController for ThemeView {
    fn title(&self) -> String {
        "Change Theme".into()
    }

    fn render(&mut self, _query: &str) -> spellbar_core::View {
        let row = |theme: &ThemeEntry| {
            let row = ListItem::new(theme.id.clone(), theme.name.clone())
                .with_subtitle(theme.source)
                .with_icon(Icon::Glyph {
                    name: "palette".into(),
                })
                .with_keywords([theme.id.clone()])
                .with_action(ActionSpec::new(USE, "Use Theme").with_shortcut("Enter"));
            if theme.id == self.current {
                row.with_accessory(Accessory::Tag {
                    text: "In Use".into(),
                })
            } else {
                row
            }
        };
        let items = self.themes.iter().map(row).collect();
        ListView {
            search: SearchBar {
                placeholder: Some("Search themes…".into()),
                filtering: true,
                dropdown: None,
            },
            sections: vec![ListSection { title: None, items }],
            // The list opens on the theme in use, so nothing changes until the selection moves.
            selected: Some(self.current.clone()),
            empty: Some(EmptyView {
                title: "No Themes".into(),
                description: Some("No theme has that name.".into()),
                icon: Icon::Glyph {
                    name: "palette".into(),
                },
            }),
            ..ListView::default()
        }
        .into()
    }

    fn set_selection(&mut self, item_id: Option<&str>) {
        let wanted = item_id
            .filter(|id| *id != self.current && self.themes.iter().any(|theme| theme.id == *id))
            .map(str::to_owned);
        if wanted == self.previewing {
            return;
        }
        match &wanted {
            Some(id) => self.host.preview(Some(id)),
            None => self.host.preview(None),
        }
        self.previewing = wanted;
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let Some(theme) = self.themes.iter().find(|theme| theme.id == item_id) else {
            return Err(ActionError::Failed(format!("No theme “{item_id}”")));
        };
        if action_id != USE {
            return Err(ActionError::Unsupported {
                item: item_id.to_owned(),
                action: action_id.to_owned(),
            });
        }
        self.host.choose(&theme.id).map_err(ActionError::Failed)?;
        // The settings now name the theme shown, so the preview ends by itself.
        self.previewing = None;
        self.current.clone_from(&theme.id);
        Ok(ActionOutcome::Hud {
            message: format!("Theme: {}", theme.name),
        }
        .into())
    }
}

/// Previews and choices for the bar of the running app.
struct DesktopThemes(AppHandle);

impl ThemeHost for DesktopThemes {
    fn preview(&self, id: Option<&str>) {
        let event = ThemePreview {
            theme_id: id.map(str::to_owned),
        };
        if let Err(error) = event.emit_to(&self.0, crate::bar::LABEL) {
            log::warn!("could not preview the theme: {error}");
        }
    }

    fn choose(&self, id: &str) -> Result<(), String> {
        crate::settings::change(&self.0, &SettingChange::ThemeId(id.to_owned()))
    }
}

/// "Change Theme": the installed themes, previewed in the bar as the selection moves.
pub fn change_theme_command(app: &AppHandle) -> Command {
    let app = app.clone();
    Command::new(
        "change-theme",
        "Change Theme",
        move |_: &str, _: &ActionContext| -> Result<Outcome, ActionError> {
            let files = app
                .try_state::<ThemesRuntime>()
                .map(|themes| themes.files())
                .unwrap_or_default();
            let current = app
                .try_state::<AppState>()
                .map(|state| state.settings().appearance.theme_id)
                .unwrap_or_default();
            Ok(Outcome::Push(Box::new(ThemeView::new(
                theme_entries(&files),
                current,
                Arc::new(DesktopThemes(app.clone())),
            ))))
        },
    )
    .with_subtitle("Appearance")
    .with_icon(Icon::Glyph {
        name: "palette".into(),
    })
    .with_keywords(&["theme", "appearance", "colors", "look", "style"])
}

/// "Toggle Light and Dark": the other of light and dark, from what the bar shows now.
pub fn toggle_appearance_command(app: &AppHandle) -> Command {
    let app = app.clone();
    Command::new(
        "toggle-appearance",
        "Toggle Light and Dark",
        move |_: &str, _: &ActionContext| -> Result<Outcome, ActionError> {
            let current = app
                .try_state::<AppState>()
                .map(|state| state.settings().appearance.theme)
                .unwrap_or_default();
            let system_dark = app
                .get_webview_window(crate::bar::LABEL)
                .and_then(|window| window.theme().ok())
                .is_some_and(|theme| theme == tauri::Theme::Dark);
            let next = toggled(current, system_dark);
            crate::settings::change(&app, &SettingChange::Theme(next))
                .map_err(ActionError::Failed)?;
            Ok(ActionOutcome::Hud {
                message: if next == Theme::Dark {
                    "Dark Appearance".into()
                } else {
                    "Light Appearance".into()
                },
            }
            .into())
        },
    )
    .with_subtitle("Appearance")
    .with_icon(Icon::Glyph {
        name: "sun-moon".into(),
    })
    .with_keywords(&["dark mode", "light mode", "appearance", "theme", "night"])
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use spellbar_core::{ViewHost, Weights};

    use super::*;
    use crate::themes::ThemeFileState;

    #[derive(Default)]
    struct FakeHost {
        previews: Mutex<Vec<Option<String>>>,
        chosen: Mutex<Vec<String>>,
    }

    impl ThemeHost for FakeHost {
        fn preview(&self, id: Option<&str>) {
            self.previews
                .lock()
                .expect("lock")
                .push(id.map(str::to_owned));
        }

        fn choose(&self, id: &str) -> Result<(), String> {
            self.chosen.lock().expect("lock").push(id.to_owned());
            Ok(())
        }
    }

    fn file(id: &str, name: &str, origin: ThemeOrigin, problems: &[&str]) -> ThemeFileState {
        ThemeFileState {
            id: id.into(),
            origin,
            path: format!("/themes/{id}.json"),
            text: serde_json::json!({ "id": id, "name": name }).to_string(),
            problems: problems.iter().map(|&problem| problem.to_owned()).collect(),
        }
    }

    #[test]
    fn lists_built_in_themes_then_usable_files() {
        let entries = theme_entries(&[
            file("acme.night", "Night", ThemeOrigin::User, &[]),
            file("acme.broken", "Broken", ThemeOrigin::User, &["no colors"]),
            file("acme.sea", "Sea", ThemeOrigin::Installed, &[]),
            file("spellbar.paper", "Paper Copy", ThemeOrigin::User, &[]),
        ]);
        let names: Vec<(&str, &str)> = entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.source))
            .collect();
        assert_eq!(names[0].1, "Built In");
        assert_eq!(entries[0].id, spellbar_builtins::general::DEFAULT_THEME_ID);
        assert_eq!(names[6..], [("Night", "My Themes"), ("Sea", "Installed")]);
        assert!(names.contains(&("Paper", "Built In")));
    }

    #[test]
    fn light_and_dark_swap_and_system_turns_to_the_other_one() {
        assert_eq!(toggled(Theme::Light, true), Theme::Dark);
        assert_eq!(toggled(Theme::Dark, false), Theme::Light);
        assert_eq!(toggled(Theme::System, true), Theme::Light);
        assert_eq!(toggled(Theme::System, false), Theme::Dark);
    }

    #[test]
    fn the_selection_is_previewed_and_closing_without_a_choice_ends_it() {
        let host = Arc::new(FakeHost::default());
        let views = ViewHost::new(Weights::default());
        let themes = theme_entries(&[]);
        let handle = views.open(Box::new(ThemeView::new(
            themes,
            "spellbar.default".into(),
            host.clone(),
        )));
        views
            .select(handle.id, Some("spellbar.paper"))
            .expect("select");
        views
            .select(handle.id, Some("spellbar.paper"))
            .expect("select");
        views
            .select(handle.id, Some("spellbar.ember"))
            .expect("select");
        // Back on the theme in use: nothing to preview.
        views
            .select(handle.id, Some("spellbar.default"))
            .expect("select");
        views
            .select(handle.id, Some("spellbar.grove"))
            .expect("select");
        views.close(handle.id);
        let previews = host.previews.lock().expect("lock").clone();
        assert_eq!(
            previews,
            [
                Some("spellbar.paper".to_owned()),
                Some("spellbar.ember".to_owned()),
                None,
                Some("spellbar.grove".to_owned()),
                None,
            ]
        );
    }

    #[test]
    fn using_a_theme_chooses_it_and_keeps_it_on_screen() {
        let host = Arc::new(FakeHost::default());
        let views = ViewHost::new(Weights::default());
        let handle = views.open(Box::new(ThemeView::new(
            theme_entries(&[]),
            "spellbar.default".into(),
            host.clone(),
        )));
        let view = views.search(handle.id, "").expect("rendered");
        let spellbar_core::View::List(list) = view else {
            panic!("not a list");
        };
        let current = list.sections[0]
            .items
            .iter()
            .find(|item| item.id == "spellbar.default")
            .expect("default");
        assert!(matches!(
            current.accessories.first(),
            Some(Accessory::Tag { text }) if text == "In Use"
        ));
        views
            .select(handle.id, Some("spellbar.midnight"))
            .expect("select");
        let outcome = views
            .perform(
                handle.id,
                "spellbar.midnight",
                USE,
                &ActionContext::default(),
            )
            .expect("used");
        assert!(matches!(outcome, ActionOutcome::Hud { message } if message == "Theme: Midnight"));
        views.close(handle.id);
        assert_eq!(*host.chosen.lock().expect("lock"), ["spellbar.midnight"]);
        // The settings name it now: no preview to end.
        assert_eq!(
            *host.previews.lock().expect("lock"),
            [Some("spellbar.midnight".to_owned())]
        );
    }
}
