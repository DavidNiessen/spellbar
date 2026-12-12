//! The user's settings for single items (BAR-5, BAR-8, APP-2): favorites, aliases, global
//! hotkeys and hidden items, kept in the commands file ([`file`]) and applied to the search
//! engine whenever it changes, by Glinto or by hand.
//!
//! [`ItemSettings`] is the engine's [`Customizer`]: it carries out the actions the engine
//! adds to every item. Favorites change in place; Set Alias… and Set Hotkey… open small
//! forms that check the value before it is saved:
//!
//! - an alias may not contain spaces, and no other item may have it (its own alias or the
//!   user's, compared like search compares aliases);
//! - a hotkey needs Ctrl, Alt or Super (function keys may stand alone), may not belong to
//!   another item, and the app ([`HotkeyHost`]) has the last word: it refuses Glinto's own
//!   hotkey and chords the operating system will not register.
//!
//! Registering hotkeys and running items when they are pressed is the app's part.

pub mod file;
mod form;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Weak};

use glinto_config::{ConfigStore, SaveError};
use glinto_core::protocol::Hotkey;
use glinto_core::{
    ActionContext, ActionError, ActionOutcome, Customizer, Item, ItemId, ItemKind, Outcome,
    SearchEngine, ToastStyle, UserAction,
};

pub use file::{CommandSettings, CommandsFile, EditError, HotkeyMode};
pub use form::{AliasForm, HotkeyForm};

/// The commands file, kept in step with the disk.
pub type CommandsStore = ConfigStore<CommandsFile>;

/// What the hotkey form needs from the app, which registers hotkeys.
pub trait HotkeyHost: Send + Sync {
    /// Why `hotkey` cannot run `item`, for the user, if it cannot: it is Glinto's own
    /// hotkey, or the operating system does not let Glinto register it.
    ///
    /// # Errors
    ///
    /// The reason, as a sentence.
    fn check(&self, item: &ItemId, hotkey: &Hotkey) -> Result<(), String>;
}

/// Applies the commands file to the engine and carries out the actions that change it.
pub struct ItemSettings {
    store: Arc<CommandsStore>,
    engine: Weak<SearchEngine>,
    hotkeys: Arc<dyn HotkeyHost>,
    /// Itself, for the forms it opens.
    this: Weak<Self>,
}

impl std::fmt::Debug for ItemSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ItemSettings")
            .field("store", &self.store)
            .finish_non_exhaustive()
    }
}

impl ItemSettings {
    /// Applies `store` to `engine` now and after every change, and makes this the engine's
    /// customizer.
    pub fn install(
        store: &Arc<CommandsStore>,
        engine: &Arc<SearchEngine>,
        hotkeys: Arc<dyn HotkeyHost>,
    ) -> Arc<Self> {
        let settings = Arc::new_cyclic(|this| Self {
            store: Arc::clone(store),
            engine: Arc::downgrade(engine),
            hotkeys,
            this: this.clone(),
        });
        engine.set_customizations(store.read(CommandsFile::customizations));
        let weak_engine = Arc::downgrade(engine);
        let weak_store = Arc::downgrade(store);
        store.on_change(move || {
            if let (Some(engine), Some(store)) = (weak_engine.upgrade(), weak_store.upgrade()) {
                engine.set_customizations(store.read(CommandsFile::customizations));
            }
        });
        engine.set_customizer(Arc::clone(&settings) as Arc<dyn Customizer>);
        settings
    }

    /// The commands file.
    pub fn store(&self) -> &Arc<CommandsStore> {
        &self.store
    }

    /// The settings of an item, if it has any.
    pub fn command(&self, id: &ItemId) -> Option<CommandSettings> {
        self.store.read(|file| file.command(id).cloned())
    }

    /// Every hotkey, with its item and mode.
    pub fn hotkeys(&self) -> Vec<(ItemId, Hotkey, HotkeyMode)> {
        self.store.read(|file| {
            file.commands()
                .iter()
                .filter_map(|command| {
                    let hotkey = command.hotkey.clone()?;
                    Some((command.id.clone(), hotkey, command.hotkey_mode))
                })
                .collect()
        })
    }

    /// An item's title, for messages that name it; its ID when no provider knows it.
    fn title_of(&self, id: &ItemId) -> String {
        self.engine
            .upgrade()
            .and_then(|engine| engine.item(id))
            .map_or_else(|| id.to_string(), |item| item.title)
    }

    fn engine(&self) -> Option<Arc<SearchEngine>> {
        self.engine.upgrade()
    }

    fn this(&self) -> Result<Arc<Self>, ActionError> {
        self.this
            .upgrade()
            .ok_or_else(|| ActionError::Failed("Glinto is shutting down".into()))
    }

    /// Edits the file, turning a refusal into a message.
    fn edit<T>(
        &self,
        change: impl FnOnce(&mut CommandsFile) -> Result<T, EditError>,
    ) -> Result<T, SaveError<EditError>> {
        self.store.edit(change)
    }

    /// A message for an edit that failed, naming the item that has an alias or hotkey.
    fn message(&self, error: &SaveError<EditError>) -> String {
        match error {
            SaveError::Edit(EditError::AliasTaken(owner)) => {
                format!("{} already has this alias", self.title_of(owner))
            }
            SaveError::Edit(EditError::HotkeyTaken(owner)) => {
                format!("{} already has this hotkey", self.title_of(owner))
            }
            other => other.to_string(),
        }
    }

    fn toast(message: &str) -> Outcome {
        ActionOutcome::Toast {
            style: ToastStyle::Success,
            message: message.to_owned(),
        }
        .into()
    }
}

impl Customizer for ItemSettings {
    fn perform(
        &self,
        item: &Item,
        action: UserAction,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let id = &item.id;
        let failed = |error: SaveError<EditError>| ActionError::Failed(self.message(&error));
        match action {
            UserAction::AddFavorite => {
                self.edit(|file| file.set_favorite(id, true))
                    .map_err(failed)?;
                Ok(Self::toast("Added to Favorites"))
            }
            UserAction::RemoveFavorite => {
                self.edit(|file| file.set_favorite(id, false))
                    .map_err(failed)?;
                Ok(Self::toast("Removed from Favorites"))
            }
            UserAction::MoveFavoriteUp | UserAction::MoveFavoriteDown => {
                let offset = if action == UserAction::MoveFavoriteUp {
                    -1
                } else {
                    1
                };
                self.edit(|file| file.move_favorite(id, offset))
                    .map_err(failed)?;
                Ok(ActionOutcome::KeepOpen.into())
            }
            UserAction::RemoveAlias => {
                self.edit(|file| file.set_alias(id, None)).map_err(failed)?;
                Ok(Self::toast("Alias Removed"))
            }
            UserAction::RemoveHotkey => {
                self.edit(|file| file.set_hotkey(id, None))
                    .map_err(failed)?;
                Ok(Self::toast("Hotkey Removed"))
            }
            UserAction::SetAlias => Ok(Outcome::Push(Box::new(AliasForm::new(self.this()?, item)))),
            UserAction::SetHotkey => Ok(Outcome::Push(Box::new(HotkeyForm::new(
                self.this()?,
                item,
                item.kind == ItemKind::Application,
            )))),
        }
    }
}
