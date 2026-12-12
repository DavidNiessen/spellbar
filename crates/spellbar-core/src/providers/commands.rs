//! Commands: named things the user can run from root search (BAR-1, BAR-6, BAR-7).
//!
//! A [`CommandsProvider`] holds a fixed set of [`Command`]s that share a provider ID and a
//! section, such as Spellbar's own commands or the system commands. Each command carries the
//! code that runs it, so built-in features need no provider of their own: they describe
//! their commands and register them here.

use std::fmt;
use std::sync::Arc;

use spellbar_protocol::ArgumentSpec;

use crate::item::{ActionSpec, Icon, Item, ItemId, ItemKind};
use crate::provider::{ActionContext, ActionError, Outcome, Provider, SectionKind};
use crate::scope::ScopeSpec;

/// The ID of the action that runs a command when it declares no actions of its own.
pub const RUN_ACTION: &str = "run";

/// The code behind a command. Gets the ID of the chosen action and the context it ran in;
/// [`ActionContext::arguments`] holds one value per declared argument, in order.
pub trait CommandHandler: Send + Sync {
    /// Runs the command.
    ///
    /// # Errors
    ///
    /// Whatever stopped the command; the bar shows it as a failure toast.
    fn run(&self, action_id: &str, context: &ActionContext) -> Result<Outcome, ActionError>;
}

impl<F> CommandHandler for F
where
    F: Fn(&str, &ActionContext) -> Result<Outcome, ActionError> + Send + Sync,
{
    fn run(&self, action_id: &str, context: &ActionContext) -> Result<Outcome, ActionError> {
        self(action_id, context)
    }
}

/// A command: what root search shows for it and the code that runs it.
#[derive(Clone)]
pub struct Command {
    name: String,
    title: String,
    subtitle: Option<String>,
    icon: Icon,
    keywords: Vec<String>,
    kind: ItemKind,
    arguments: Vec<ArgumentSpec>,
    actions: Vec<ActionSpec>,
    fallback: bool,
    handler: Arc<dyn CommandHandler>,
}

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Command")
            .field("name", &self.name)
            .field("title", &self.title)
            .field("arguments", &self.arguments)
            .field("fallback", &self.fallback)
            .finish_non_exhaustive()
    }
}

impl Command {
    /// A command named `name` (unique within its provider, part of its item ID) and shown as
    /// `title`. Without further actions it has a single primary action, "Run Command".
    pub fn new(
        name: impl Into<String>,
        title: impl Into<String>,
        handler: impl CommandHandler + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            title: title.into(),
            subtitle: None,
            icon: Icon::Glyph {
                name: "command".into(),
            },
            keywords: Vec::new(),
            kind: ItemKind::Command,
            arguments: Vec::new(),
            actions: Vec::new(),
            fallback: false,
            handler: Arc::new(handler),
        }
    }

    /// The name, unique within the provider.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Sets the line under the title.
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Sets the icon.
    #[must_use]
    pub fn with_icon(mut self, icon: Icon) -> Self {
        self.icon = icon;
        self
    }

    /// Adds words the command is also found by.
    #[must_use]
    pub fn with_keywords<S: AsRef<str>>(mut self, keywords: &[S]) -> Self {
        self.keywords
            .extend(keywords.iter().map(|k| k.as_ref().to_owned()));
        self
    }

    /// Sets the item kind (default [`ItemKind::Command`]).
    #[must_use]
    pub fn with_kind(mut self, kind: ItemKind) -> Self {
        self.kind = kind;
        self
    }

    /// Adds an inline argument (BAR-6).
    ///
    /// # Panics
    ///
    /// When the command already has [`ArgumentSpec::MAX_PER_COMMAND`] arguments, or one
    /// with the same name: both are programming errors in a built-in command.
    #[must_use]
    pub fn with_argument(mut self, argument: ArgumentSpec) -> Self {
        assert!(
            self.arguments.len() < ArgumentSpec::MAX_PER_COMMAND,
            "command {} declares more than {} arguments",
            self.name,
            ArgumentSpec::MAX_PER_COMMAND
        );
        assert!(
            self.arguments.iter().all(|a| a.name != argument.name),
            "command {} declares argument {} twice",
            self.name,
            argument.name
        );
        self.arguments.push(argument);
        self
    }

    /// Adds an action. The first one is the primary action (↵). Without any, the command
    /// has one primary action, [`RUN_ACTION`].
    #[must_use]
    pub fn with_action(mut self, action: ActionSpec) -> Self {
        self.actions.push(action);
        self
    }

    /// Offers the command as a fallback (BAR-7): when the query matches little, it is listed
    /// under "Use … with" and runs with the query as its first argument. Only commands whose
    /// first argument takes text can be fallbacks.
    ///
    /// # Panics
    ///
    /// When the command's first argument is not a text argument.
    #[must_use]
    pub fn as_fallback(mut self) -> Self {
        assert!(
            self.arguments
                .first()
                .is_some_and(|a| a.kind == spellbar_protocol::ArgumentKind::Text),
            "fallback command {} must take text as its first argument",
            self.name
        );
        self.fallback = true;
        self
    }

    fn item(&self, provider: &str) -> Item {
        let mut item = Item::new(ItemId::new(provider, &self.name), &*self.title)
            .with_kind(self.kind)
            .with_icon(self.icon.clone())
            .with_keywords(&self.keywords);
        item.subtitle.clone_from(&self.subtitle);
        item.arguments.clone_from(&self.arguments);
        item.actions = if self.actions.is_empty() {
            vec![ActionSpec::new(RUN_ACTION, "Run Command").with_shortcut("Enter")]
        } else {
            self.actions.clone()
        };
        item
    }
}

/// A fixed set of commands under one provider ID and section.
#[derive(Debug)]
pub struct CommandsProvider {
    id: String,
    section: SectionKind,
    commands: Vec<Command>,
    items: Arc<[Item]>,
    scopes: Vec<ScopeSpec>,
}

impl CommandsProvider {
    /// A provider for these commands.
    ///
    /// # Panics
    ///
    /// When two commands share a name.
    pub fn new(id: impl Into<String>, section: SectionKind, commands: Vec<Command>) -> Self {
        let id = id.into();
        for (i, command) in commands.iter().enumerate() {
            assert!(
                commands[..i].iter().all(|c| c.name != command.name),
                "provider {id} has two commands named {}",
                command.name
            );
        }
        let items = commands.iter().map(|c| c.item(&id)).collect();
        Self {
            id,
            section,
            commands,
            items,
            scopes: Vec::new(),
        }
    }

    /// Declares a scope (BAR-17), such as one that searches the view of one of the
    /// commands.
    #[must_use]
    pub fn with_scope(mut self, scope: ScopeSpec) -> Self {
        self.scopes.push(scope);
        self
    }

    fn command(&self, item: &Item) -> Option<&Command> {
        self.commands.iter().find(|c| c.name == item.id.key())
    }
}

impl Provider for CommandsProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn section(&self) -> SectionKind {
        self.section
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::clone(&self.items)
    }

    fn scopes(&self) -> Vec<ScopeSpec> {
        self.scopes.clone()
    }

    fn fallbacks(&self) -> Vec<Item> {
        self.commands
            .iter()
            .zip(self.items.iter())
            .filter(|(command, _)| command.fallback)
            .map(|(_, item)| item.clone())
            .collect()
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let command = self
            .command(item)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        command.handler.run(action_id, context)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::ActionOutcome;

    fn echo() -> Command {
        Command::new("echo", "Echo Text", |_: &str, context: &ActionContext| {
            Ok(ActionOutcome::CopyText {
                text: context.arguments.join(" "),
            }
            .into())
        })
        .with_argument(ArgumentSpec::text("text", "Text"))
    }

    #[test]
    fn commands_become_items_with_a_default_run_action() {
        let provider = CommandsProvider::new("spellbar", SectionKind::Commands, vec![echo()]);
        let items = provider.items();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id.as_str(), "spellbar:echo");
        assert_eq!(items[0].kind, ItemKind::Command);
        assert_eq!(items[0].arguments.len(), 1);
        assert_eq!(items[0].actions[0].id, RUN_ACTION);
        assert!(provider.fallbacks().is_empty());
    }

    #[test]
    fn perform_runs_the_handler_with_the_context() {
        let provider = CommandsProvider::new("spellbar", SectionKind::Commands, vec![echo()]);
        let item = provider.items()[0].clone();
        let context = ActionContext {
            arguments: vec!["hi".into()],
            ..ActionContext::default()
        };
        let outcome = provider.perform(&item, RUN_ACTION, &context).expect("run");
        assert_eq!(
            outcome.into_action(),
            Some(ActionOutcome::CopyText { text: "hi".into() })
        );
    }

    #[test]
    fn fallbacks_are_listed_in_declaration_order() {
        let provider = CommandsProvider::new(
            "web",
            SectionKind::Commands,
            vec![
                echo().as_fallback(),
                Command::new("noop", "Nothing", |_: &str, _: &ActionContext| {
                    Ok(ActionOutcome::KeepOpen.into())
                }),
            ],
        );
        let fallbacks = provider.fallbacks();
        assert_eq!(fallbacks.len(), 1);
        assert_eq!(fallbacks[0].id.as_str(), "web:echo");
    }

    #[test]
    #[should_panic(expected = "must take text")]
    fn fallbacks_need_a_text_argument() {
        let _ = Command::new("noop", "Nothing", |_: &str, _: &ActionContext| {
            Ok(ActionOutcome::KeepOpen.into())
        })
        .as_fallback();
    }

    #[test]
    #[should_panic(expected = "two commands named echo")]
    fn names_are_unique() {
        let _ = CommandsProvider::new("spellbar", SectionKind::Commands, vec![echo(), echo()]);
    }
}
