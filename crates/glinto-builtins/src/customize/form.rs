//! The forms that ask for an alias and for a hotkey.

use std::sync::Arc;

use glinto_config::SaveError;
use glinto_core::protocol::{
    ActionSpec as Action, Dropdown, FormErrors, FormView, Hotkey, HotkeyField, TextField, View,
};
use glinto_core::{
    ActionContext, ActionError, ActionOutcome, DropdownOption, Item, ItemId, Outcome,
    ViewController,
};

use super::ItemSettings;
use super::file::{EditError, HotkeyMode, check_alias};

const SAVE: &str = "save";
const ALIAS: &str = "alias";
const HOTKEY: &str = "hotkey";
const MODE: &str = "mode";

/// Rejects the form with a message under one field.
fn invalid(field: &str, message: impl Into<String>) -> Outcome {
    ActionOutcome::Invalid {
        errors: FormErrors::new().with_field(field, message),
    }
    .into()
}

fn unsupported(action_id: &str) -> ActionError {
    ActionError::Unsupported {
        item: String::new(),
        action: action_id.to_owned(),
    }
}

fn values(context: &ActionContext) -> Result<&glinto_core::FormValues, ActionError> {
    context
        .form
        .as_ref()
        .ok_or_else(|| ActionError::Failed("The form sent no values".into()))
}

/// Asks for an item's alias (BAR-8).
#[derive(Debug)]
pub struct AliasForm {
    settings: Arc<ItemSettings>,
    item: ItemId,
    title: String,
    /// What the field shows: the alias so far, then what was typed.
    value: String,
    editing: bool,
}

impl AliasForm {
    /// A form for `item`'s alias, starting with the user's alias if it has one.
    pub fn new(settings: Arc<ItemSettings>, item: &Item) -> Self {
        let current = settings
            .command(&item.id)
            .and_then(|command| command.alias)
            .unwrap_or_default();
        Self {
            settings,
            item: item.id.clone(),
            title: item.title.clone(),
            editing: !current.is_empty(),
            value: current,
        }
    }
}

impl ViewController for AliasForm {
    fn title(&self) -> String {
        if self.editing {
            "Edit Alias".into()
        } else {
            "Set Alias".into()
        }
    }

    fn render(&mut self, _query: &str) -> View {
        FormView::new(
            vec![
                TextField::new(ALIAS, "Alias")
                    .with_placeholder("A short word, such as ff")
                    .with_value(self.value.clone())
                    .with_info(format!(
                        "Typing the alias in the bar puts {} first.",
                        self.title
                    ))
                    .required()
                    .text(),
            ],
            vec![Action::new(SAVE, "Save Alias").with_shortcut("mod+Enter")],
        )
        .with_description(format!("An alias for {}.", self.title))
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if action_id != SAVE {
            return Err(unsupported(action_id));
        }
        let typed = values(context)?.text(ALIAS).unwrap_or_default().to_owned();
        self.value.clone_from(&typed);
        let alias = match check_alias(&typed) {
            Ok(alias) => alias.to_owned(),
            Err(error) => return Ok(invalid(ALIAS, error.to_string())),
        };
        if let Some(owner) = self
            .settings
            .engine()
            .and_then(|engine| engine.alias_owner(&alias, &self.item))
        {
            return Ok(invalid(
                ALIAS,
                format!("“{alias}” is already the alias of {}", owner.title),
            ));
        }
        match self
            .settings
            .edit(|file| file.set_alias(&self.item, Some(&alias)))
        {
            Ok(()) => Ok(ActionOutcome::Pop.into()),
            Err(error @ SaveError::Edit(EditError::AliasTaken(_) | EditError::InvalidAlias(_))) => {
                Ok(invalid(ALIAS, self.settings.message(&error)))
            }
            Err(error) => Ok(ActionOutcome::Invalid {
                errors: FormErrors::new().with_message(self.settings.message(&error)),
            }
            .into()),
        }
    }
}

/// Records an item's global hotkey (BAR-8, APP-2).
#[derive(Debug)]
pub struct HotkeyForm {
    settings: Arc<ItemSettings>,
    item: ItemId,
    title: String,
    /// Applications can be hidden again with the hotkey.
    app: bool,
    hotkey: String,
    mode: HotkeyMode,
    editing: bool,
}

impl HotkeyForm {
    /// A form for `item`'s hotkey, starting with its hotkey if it has one. `app` offers the
    /// choice to hide the application when it is in front.
    pub fn new(settings: Arc<ItemSettings>, item: &Item, app: bool) -> Self {
        let current = settings.command(&item.id);
        let hotkey = current
            .as_ref()
            .and_then(|command| command.hotkey.as_ref())
            .map(ToString::to_string)
            .unwrap_or_default();
        Self {
            settings,
            item: item.id.clone(),
            title: item.title.clone(),
            app,
            editing: !hotkey.is_empty(),
            hotkey,
            mode: current.map_or(HotkeyMode::Open, |command| command.hotkey_mode),
        }
    }

    /// Why `hotkey` cannot be this item's, if it cannot.
    fn conflict(&self, hotkey: &Hotkey) -> Option<String> {
        let owner = self
            .settings
            .store
            .read(|file| file.hotkey_owner(hotkey).cloned())
            .filter(|owner| *owner != self.item);
        if let Some(owner) = owner {
            return Some(format!(
                "{hotkey} already runs {}",
                self.settings.title_of(&owner)
            ));
        }
        self.settings.hotkeys.check(&self.item, hotkey).err()
    }
}

impl ViewController for HotkeyForm {
    fn title(&self) -> String {
        if self.editing {
            "Change Hotkey".into()
        } else {
            "Set Hotkey".into()
        }
    }

    fn render(&mut self, _query: &str) -> View {
        let mut fields = vec![
            HotkeyField::new(HOTKEY, "Hotkey")
                .with_placeholder("Press a key combination")
                .with_value(self.hotkey.clone())
                .with_info("Works in every app. Backspace clears it.")
                .required()
                .into(),
        ];
        if self.app {
            fields.push(
                Dropdown::new(
                    MODE,
                    "When Pressed",
                    vec![
                        DropdownOption::new(
                            HotkeyMode::Open.as_str(),
                            format!("Open {}", self.title),
                        ),
                        DropdownOption::new(
                            HotkeyMode::Toggle.as_str(),
                            format!("Open {}, or hide it when it is in front", self.title),
                        ),
                    ],
                )
                .with_value(self.mode.as_str())
                .into(),
            );
        }
        FormView::new(
            fields,
            vec![Action::new(SAVE, "Save Hotkey").with_shortcut("mod+Enter")],
        )
        .with_description(format!("A global hotkey for {}.", self.title))
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if action_id != SAVE {
            return Err(unsupported(action_id));
        }
        let values = values(context)?;
        values
            .text(HOTKEY)
            .unwrap_or_default()
            .clone_into(&mut self.hotkey);
        self.mode = match values.text(MODE) {
            Some("toggle") if self.app => HotkeyMode::Toggle,
            _ => HotkeyMode::Open,
        };
        let hotkey: Hotkey = match self.hotkey.parse() {
            Ok(hotkey) => hotkey,
            Err(error) => return Ok(invalid(HOTKEY, error.to_string())),
        };
        if let Some(message) = self.conflict(&hotkey) {
            return Ok(invalid(HOTKEY, message));
        }
        let mode = self.mode;
        match self
            .settings
            .edit(|file| file.set_hotkey(&self.item, Some((&hotkey, mode))))
        {
            Ok(()) => Ok(ActionOutcome::Pop.into()),
            Err(error @ SaveError::Edit(EditError::HotkeyTaken(_))) => {
                Ok(invalid(HOTKEY, self.settings.message(&error)))
            }
            Err(error) => Ok(ActionOutcome::Invalid {
                errors: FormErrors::new().with_message(self.settings.message(&error)),
            }
            .into()),
        }
    }
}
