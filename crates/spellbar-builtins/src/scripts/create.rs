//! "Create Script Command": a form that writes a new script from a template into the scripts
//! folder and opens it in the text editor.

use std::sync::Arc;

use spellbar_core::protocol::{
    ActionSpec as Action, Dropdown, FormErrors, FormField, FormView, TextField, View,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, DropdownOption, Outcome, ViewController,
};

use super::Scripts;
use super::header::Mode;
use super::templates::{self, Language, NewScript};

const CREATE: &str = "create";
const TITLE: &str = "title";
const MODE: &str = "mode";
const LANGUAGE: &str = "language";
const PACKAGE: &str = "package";
const DESCRIPTION: &str = "description";

/// Asks for a new script's title, mode and language.
#[derive(Debug)]
pub struct CreateScriptForm {
    scripts: Arc<Scripts>,
}

impl CreateScriptForm {
    /// An empty form.
    pub fn new(scripts: Arc<Scripts>) -> Self {
        Self { scripts }
    }
}

fn mode_option(mode: Mode) -> DropdownOption {
    let title = match mode {
        Mode::Full => "Full: show the output in a view",
        Mode::Compact => "Compact: show the last line in the HUD",
        Mode::Silent => "Silent: show only failures",
        Mode::Inline => "Inline: show the output in search, refreshed",
        Mode::List => "List: print JSON items to choose from",
        Mode::Dmenu => "dmenu: print lines to choose from",
        Mode::JsonRpc => "JSON-RPC: answer queries over standard input and output",
    };
    DropdownOption::new(mode.name(), title)
}

impl ViewController for CreateScriptForm {
    fn title(&self) -> String {
        "Create Script Command".into()
    }

    fn render(&mut self, _query: &str) -> View {
        let languages = Language::available();
        FormView::new(
            vec![
                TextField::new(TITLE, "Title")
                    .with_placeholder("Open Pull Requests")
                    .required()
                    .text(),
                Dropdown::new(
                    MODE,
                    "Mode",
                    Mode::OFFERED.into_iter().map(mode_option).collect(),
                )
                .with_info("What happens with what the script prints.")
                .into(),
                Dropdown::new(
                    LANGUAGE,
                    "Language",
                    languages
                        .iter()
                        .map(|language| DropdownOption::new(language.id(), language.title()))
                        .collect(),
                )
                .into(),
                FormField::Separator,
                TextField::new(PACKAGE, "Package")
                    .with_placeholder("Developer Tools")
                    .with_info("Shown under the title; groups related scripts.")
                    .text(),
                TextField::new(DESCRIPTION, "Description")
                    .with_placeholder("Lists the pull requests waiting for my review")
                    .text(),
                FormField::Description {
                    title: None,
                    text: format!(
                        "The script is saved in {} and opens in your text editor.",
                        self.scripts.library.default_folder().display()
                    ),
                },
            ],
            vec![Action::new(CREATE, "Create Script").with_shortcut("mod+Enter")],
        )
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if action_id != CREATE {
            return Err(ActionError::Unsupported {
                item: String::new(),
                action: action_id.to_owned(),
            });
        }
        let values = context
            .form
            .as_ref()
            .ok_or_else(|| ActionError::Failed("The form sent no values".into()))?;
        let text = |id: &str| values.text(id).unwrap_or_default().trim().to_owned();
        let title = text(TITLE);
        if title.is_empty() {
            return Ok(invalid(TITLE, "Give the command a title"));
        }
        let mode = Mode::OFFERED
            .into_iter()
            .find(|mode| mode.name() == text(MODE))
            .unwrap_or_default();
        let Some(language) = Language::from_id(&text(LANGUAGE)) else {
            return Ok(invalid(LANGUAGE, "Choose a language"));
        };
        let script = NewScript {
            title,
            mode,
            language,
            package_name: text(PACKAGE),
            description: text(DESCRIPTION),
        };
        let library = &self.scripts.library;
        let path = templates::file_name(library.default_folder(), &script.title, language);
        templates::write_new(&path, &templates::render(&script)).map_err(|error| {
            ActionError::Failed(format!("Could not create {}: {error}", path.display()))
        })?;
        library.rescan();
        if let Err(error) = self.scripts.host.edit_file(&path) {
            log::warn!("cannot open {} for editing: {error}", path.display());
        }
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(ActionOutcome::Hud {
            message: format!("Created {name}"),
        }
        .into())
    }
}

fn invalid(field: &str, message: &str) -> Outcome {
    ActionOutcome::Invalid {
        errors: FormErrors::new().with_field(field, message),
    }
    .into()
}
