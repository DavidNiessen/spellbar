//! The user's settings for single items: favorites, aliases, global hotkeys and hidden items
//! (BAR-5, BAR-8), and the actions to change them that the engine adds to every item.
//!
//! The engine only applies [`Customizations`] and lists the actions; where they are stored
//! and how an alias or hotkey is asked for belongs to the app, which installs a
//! [`Customizer`] with [`SearchEngine::set_customizer`](crate::SearchEngine::set_customizer).
//! Without one, items get no such actions.

use std::collections::{HashMap, HashSet};

use spellbar_protocol::ActionSpec;

use crate::item::{Item, ItemId};
use crate::provider::{ActionContext, ActionError, Outcome};

/// The user's settings for items, applied to every index.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Customizations {
    /// Favorites, in display order (BAR-5).
    pub favorites: Vec<ItemId>,
    /// Aliases that replace an item's own (BAR-8).
    pub aliases: HashMap<ItemId, String>,
    /// Global hotkeys, as the text to show (`Ctrl+Alt+T`); the app registers them.
    pub hotkeys: HashMap<ItemId, String>,
    /// Items left out of root search and the empty state. Their hotkeys still work.
    pub disabled: HashSet<ItemId>,
    /// Keywords of scopes (BAR-17) by scope ID, replacing the defaults; an empty list turns
    /// the scope off.
    pub scopes: HashMap<String, Vec<String>>,
}

/// An action the engine adds to items so the user can change their [`Customizations`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UserAction {
    /// Pins the item to the empty state.
    AddFavorite,
    /// Unpins it.
    RemoveFavorite,
    /// Moves it one place up among the favorites.
    MoveFavoriteUp,
    /// Moves it one place down among the favorites.
    MoveFavoriteDown,
    /// Asks for an alias.
    SetAlias,
    /// Removes the user's alias.
    RemoveAlias,
    /// Asks for a global hotkey.
    SetHotkey,
    /// Removes the hotkey.
    RemoveHotkey,
}

impl UserAction {
    /// Every user action.
    pub const ALL: [Self; 8] = [
        Self::AddFavorite,
        Self::RemoveFavorite,
        Self::MoveFavoriteUp,
        Self::MoveFavoriteDown,
        Self::SetAlias,
        Self::RemoveAlias,
        Self::SetHotkey,
        Self::RemoveHotkey,
    ];

    /// The action's ID. All start with `user.`, which providers must not use.
    pub fn id(self) -> &'static str {
        match self {
            Self::AddFavorite => "user.add-favorite",
            Self::RemoveFavorite => "user.remove-favorite",
            Self::MoveFavoriteUp => "user.move-favorite-up",
            Self::MoveFavoriteDown => "user.move-favorite-down",
            Self::SetAlias => "user.set-alias",
            Self::RemoveAlias => "user.remove-alias",
            Self::SetHotkey => "user.set-hotkey",
            Self::RemoveHotkey => "user.remove-hotkey",
        }
    }

    /// The user action with this ID.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }
}

/// Carries out [`UserAction`]s: stores the change, or opens a form that asks for an alias or
/// a hotkey. Provided by the app.
pub trait Customizer: Send + Sync {
    /// Runs `action` for `item`, which is shown with its current customizations.
    ///
    /// # Errors
    ///
    /// Fails when the change cannot be stored.
    fn perform(
        &self,
        item: &Item,
        action: UserAction,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError>;
}

/// Where an item stands, for the actions it gets.
pub(crate) struct ItemState {
    /// Its place among the favorites and how many there are.
    pub(crate) favorite: Option<(usize, usize)>,
    pub(crate) alias: bool,
    pub(crate) hotkey: bool,
}

/// The user actions for an item, after its own actions.
pub(crate) fn actions(state: &ItemState) -> Vec<ActionSpec> {
    let mut actions = Vec::with_capacity(5);
    match state.favorite {
        None => actions.push(
            action(UserAction::AddFavorite, "Add to Favorites").with_shortcut(FAVORITE_SHORTCUT),
        ),
        Some((position, count)) => {
            actions.push(
                action(UserAction::RemoveFavorite, "Remove from Favorites")
                    .with_shortcut(FAVORITE_SHORTCUT),
            );
            if position > 0 {
                actions.push(
                    action(UserAction::MoveFavoriteUp, "Move Up in Favorites")
                        .with_shortcut("mod+alt+arrowup"),
                );
            }
            if position + 1 < count {
                actions.push(
                    action(UserAction::MoveFavoriteDown, "Move Down in Favorites")
                        .with_shortcut("mod+alt+arrowdown"),
                );
            }
        }
    }
    if state.alias {
        actions.push(action(UserAction::SetAlias, "Edit Alias…"));
        actions.push(action(UserAction::RemoveAlias, "Remove Alias"));
    } else {
        actions.push(action(UserAction::SetAlias, "Set Alias…"));
    }
    if state.hotkey {
        actions.push(action(UserAction::SetHotkey, "Change Hotkey…"));
        actions.push(action(UserAction::RemoveHotkey, "Remove Hotkey"));
    } else {
        actions.push(action(UserAction::SetHotkey, "Set Hotkey…"));
    }
    actions
}

/// Adds an item to the favorites or removes it.
const FAVORITE_SHORTCUT: &str = "mod+shift+a";

fn action(action: UserAction, title: &str) -> ActionSpec {
    ActionSpec::new(action.id(), title)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(state: &ItemState) -> Vec<String> {
        actions(state).into_iter().map(|a| a.title).collect()
    }

    #[test]
    fn ids_round_trip() {
        for action in UserAction::ALL {
            assert_eq!(UserAction::from_id(action.id()), Some(action));
            assert!(action.id().starts_with("user."));
        }
        assert_eq!(UserAction::from_id("open"), None);
    }

    #[test]
    fn actions_follow_the_state() {
        let plain = ItemState {
            favorite: None,
            alias: false,
            hotkey: false,
        };
        assert_eq!(
            titles(&plain),
            ["Add to Favorites", "Set Alias…", "Set Hotkey…"]
        );
        let first = ItemState {
            favorite: Some((0, 2)),
            alias: true,
            hotkey: true,
        };
        assert_eq!(
            titles(&first),
            [
                "Remove from Favorites",
                "Move Down in Favorites",
                "Edit Alias…",
                "Remove Alias",
                "Change Hotkey…",
                "Remove Hotkey"
            ]
        );
        let last = ItemState {
            favorite: Some((1, 2)),
            ..plain
        };
        assert_eq!(titles(&last)[1], "Move Up in Favorites");
        let only = ItemState {
            favorite: Some((0, 1)),
            alias: false,
            hotkey: false,
        };
        assert_eq!(titles(&only).len(), 3);
    }
}
