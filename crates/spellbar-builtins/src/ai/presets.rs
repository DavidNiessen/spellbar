//! Presets in the bar (AI-11): each preset is a command, "Ask <name>", that takes a question
//! and answers it with the preset's instructions, model or provider and temperature.

use std::sync::Arc;

use spellbar_core::protocol::{ActionSpec as Action, ArgumentSpec};
use spellbar_core::{ActionContext, ActionError, Item, ItemKind, Outcome, Provider, SectionKind};

use super::{Ai, glyph};

/// Provider ID of the presets' commands.
pub const PRESETS_PROVIDER: &str = "ai-presets";

/// The presets as bar commands.
#[derive(Debug)]
pub struct PresetsProvider(Arc<Ai>);

impl PresetsProvider {
    /// Commands for `ai`'s presets.
    pub fn new(ai: &Arc<Ai>) -> Self {
        Self(Arc::clone(ai))
    }
}

impl Provider for PresetsProvider {
    fn id(&self) -> &str {
        PRESETS_PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Commands
    }

    fn items(&self) -> Arc<[Item]> {
        self.0
            .presets()
            .iter()
            .map(|preset| {
                let mut item = Item::new(
                    format!("{PRESETS_PROVIDER}:{}", preset.id),
                    format!("Ask {}", preset.name),
                );
                item.kind = ItemKind::Command;
                item.icon = glyph("sparkles");
                item.subtitle = Some("AI Preset".into());
                item.keywords = vec!["ai".into(), "preset".into(), preset.name.to_lowercase()];
                item.arguments = vec![ArgumentSpec::text("question", "Question")];
                item.actions = vec![Action::new("ask", "Ask").with_shortcut("Enter")];
                item.payload = Some(Arc::from(preset.id.as_str()));
                item
            })
            .collect()
    }

    fn perform(
        &self,
        item: &Item,
        _action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let id = item.payload.as_deref().unwrap_or_default();
        let presets = self.0.presets();
        let preset = presets
            .iter()
            .find(|preset| preset.id == id)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        let question = context
            .arguments
            .first()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .ok_or_else(|| ActionError::Failed("Type a question".into()))?;
        Ok(Outcome::Push(Box::new(
            self.0.ask_preset(&question, preset),
        )))
    }
}
