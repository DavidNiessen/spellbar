//! The form that creates and edits a quicklink.

use std::sync::Arc;

use spellbar_core::protocol::{
    ActionSpec as Action, Dropdown, DropdownSection, FormErrors, FormField, FormView, TextField,
    View,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, DropdownOption, Outcome, ViewController,
};

use super::{EditError, Quicklink, QuicklinkFields, Quicklinks, StoreError};

const SAVE: &str = "save";
const NAME: &str = "name";
const LINK: &str = "link";
const OPEN_WITH: &str = "open-with";
const ICON: &str = "icon";

/// The "Open With" value that means the default application.
const DEFAULT_APP: &str = "@default";

/// Shown under the link field, here and in the settings window's editor.
pub const LINK_HELP: &str = "A URL, an app link or a file or folder path. Placeholders: \
{argument name=\"…\"} asks for a value when it opens, {clipboard}, {selection}, {date}. In URLs \
their values are encoded; add | raw to insert a value as it is.";

#[derive(Debug, Clone)]
enum Mode {
    Create,
    Edit(String),
}

/// Creates or edits a quicklink.
#[derive(Debug)]
pub struct QuicklinkForm {
    quicklinks: Arc<Quicklinks>,
    mode: Mode,
    initial: QuicklinkFields,
}

impl QuicklinkForm {
    /// A form for a new quicklink that starts with `initial`, such as a preset or a file.
    pub fn create(quicklinks: Arc<Quicklinks>, initial: QuicklinkFields) -> Self {
        Self {
            quicklinks,
            mode: Mode::Create,
            initial,
        }
    }

    /// A form to change `quicklink`.
    pub fn edit(quicklinks: Arc<Quicklinks>, quicklink: &Quicklink) -> Self {
        Self {
            quicklinks,
            mode: Mode::Edit(quicklink.id.clone()),
            initial: quicklink.into(),
        }
    }

    /// A form for a new quicklink that starts as a copy of `quicklink`.
    pub fn duplicate(quicklinks: Arc<Quicklinks>, quicklink: &Quicklink) -> Self {
        let mut initial = QuicklinkFields::from(quicklink);
        initial.name = format!("{} Copy", quicklink.name);
        Self::create(quicklinks, initial)
    }

    fn open_with_field(&self) -> FormField {
        let mut apps: Vec<DropdownOption> = self
            .quicklinks
            .apps()
            .entries()
            .into_iter()
            .map(|app| DropdownOption::new(app.id.to_string(), app.name))
            .collect();
        let chosen = &self.initial.open_with;
        if !chosen.is_empty() && !apps.iter().any(|option| &option.value == chosen) {
            // Keep a choice made on another computer or before an app was removed.
            apps.insert(
                0,
                DropdownOption::new(chosen.clone(), format!("{chosen} (not installed)")),
            );
        }
        let value = if chosen.is_empty() {
            DEFAULT_APP.to_owned()
        } else {
            chosen.clone()
        };
        Dropdown::new(OPEN_WITH, "Open With", Vec::new())
            .with_sections(vec![
                DropdownSection {
                    title: None,
                    options: vec![DropdownOption::new(DEFAULT_APP, "Default application")],
                },
                DropdownSection {
                    title: Some("Applications".into()),
                    options: apps,
                },
            ])
            .with_value(value)
            .into()
    }
}

impl ViewController for QuicklinkForm {
    fn title(&self) -> String {
        match self.mode {
            Mode::Create => "Create Quicklink".into(),
            Mode::Edit(_) => "Edit Quicklink".into(),
        }
    }

    fn render(&mut self, _query: &str) -> View {
        let submit = match self.mode {
            Mode::Create => "Create Quicklink",
            Mode::Edit(_) => "Save Quicklink",
        };
        FormView::new(
            vec![
                TextField::new(NAME, "Name")
                    .with_placeholder("Search Crates")
                    .with_value(self.initial.name.clone())
                    .required()
                    .text(),
                TextField::new(LINK, "Link")
                    .with_placeholder("https://crates.io/search?q={argument name=\"Crate\"}")
                    .with_value(self.initial.link.clone())
                    .with_info(LINK_HELP)
                    .required()
                    .text(),
                self.open_with_field(),
                TextField::new(ICON, "Icon")
                    .with_placeholder("📦")
                    .with_value(self.initial.icon.clone())
                    .with_info("An emoji. Leave empty to use the app's or the link's icon.")
                    .text(),
            ],
            vec![Action::new(SAVE, submit).with_shortcut("mod+Enter")],
        )
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if action_id != SAVE {
            return Err(ActionError::Unsupported {
                item: String::new(),
                action: action_id.to_owned(),
            });
        }
        let values = context
            .form
            .as_ref()
            .ok_or_else(|| ActionError::Failed("The form sent no values".into()))?;
        let open_with = values.text(OPEN_WITH).unwrap_or_default();
        let fields = QuicklinkFields {
            name: values.text(NAME).unwrap_or_default().to_owned(),
            link: values.text(LINK).unwrap_or_default().to_owned(),
            open_with: if open_with == DEFAULT_APP {
                String::new()
            } else {
                open_with.to_owned()
            },
            icon: values.text(ICON).unwrap_or_default().to_owned(),
        };
        // Keep what was typed if the view renders again, for example after an error.
        self.initial = fields.clone();
        let store = self.quicklinks.store();
        let saved = match &self.mode {
            Mode::Create => store.edit(|file| file.add(&fields)),
            Mode::Edit(id) => store.edit(|file| file.update(id, &fields)),
        };
        match saved {
            Ok(quicklink) => Ok(match self.mode {
                Mode::Create => ActionOutcome::Hud {
                    message: format!("Created “{}”", quicklink.name),
                },
                Mode::Edit(_) => ActionOutcome::Pop,
            }
            .into()),
            Err(StoreError::Edit(EditError::Field(field, message))) => Ok(ActionOutcome::Invalid {
                errors: FormErrors::new().with_field(field, message),
            }
            .into()),
            Err(error) => Ok(ActionOutcome::Invalid {
                errors: FormErrors::new().with_message(error.to_string()),
            }
            .into()),
        }
    }
}
