//! Inline calculator answers (CALC-1, CALC-2, BAR-4).

use std::sync::{Arc, PoisonError, RwLock};

use spellbar_calc::{Answer, AnswerKind, Calculator, RateTable, Settings};

use crate::item::{Accessory, ActionSpec, Icon, Item, ItemId, ItemKind};
use crate::provider::{ActionContext, ActionError, ActionOutcome, Outcome, Provider, SectionKind};

/// ID of the answer item. There is at most one answer per query, so it is fixed.
pub const ANSWER_ID: &str = "calculator:answer";

/// Turns calculations into an answer item: ↵ copies the plain value, ⌘↵ pastes it.
#[derive(Debug)]
pub struct CalculatorProvider {
    calculator: RwLock<Calculator>,
    empty: Arc<[Item]>,
}

impl Default for CalculatorProvider {
    fn default() -> Self {
        Self::new(Settings::default())
    }
}

impl CalculatorProvider {
    /// A provider with these calculator settings.
    pub fn new(settings: Settings) -> Self {
        Self {
            calculator: RwLock::new(Calculator::new(settings)),
            empty: Arc::from(Vec::new()),
        }
    }

    /// Replaces the calculator settings.
    pub fn set_settings(&self, settings: Settings) {
        self.calculator
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .set_settings(settings);
    }

    /// Replaces the currency rates (fetched and cached by the caller).
    pub fn set_rates(&self, rates: Option<RateTable>) {
        self.calculator
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .set_rates(rates);
    }
}

fn kind_label(kind: AnswerKind) -> (&'static str, &'static str) {
    match kind {
        AnswerKind::Unit => ("Conversion", "ruler"),
        AnswerKind::Currency => ("Currency", "banknote"),
        AnswerKind::Time => ("Time", "clock"),
        AnswerKind::Date => ("Date", "calendar"),
        AnswerKind::Duration => ("Duration", "timer"),
        AnswerKind::Base => ("Number Base", "binary"),
        AnswerKind::Percentage => ("Percentage", "percent"),
        _ => ("Math", "calculator"),
    }
}

fn answer_item(query: &str, answer: Answer) -> Item {
    let (label, glyph) = kind_label(answer.kind);
    let mut item = Item::new(ItemId::from(ANSWER_ID), answer.display)
        .with_subtitle(answer.explanation.unwrap_or_else(|| query.to_owned()))
        .with_kind(ItemKind::Answer)
        .with_icon(Icon::Glyph { name: glyph.into() })
        .with_action(ActionSpec::new("copy", "Copy Answer").with_shortcut("Enter"))
        .with_action(ActionSpec::new("paste", "Paste Answer").with_shortcut("mod+Enter"));
    item.accessories.push(Accessory::Tag { text: label.into() });
    item.payload = Some(answer.raw.into());
    item
}

impl Provider for CalculatorProvider {
    fn id(&self) -> &'static str {
        "calculator"
    }

    fn section(&self) -> SectionKind {
        SectionKind::Answer
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::clone(&self.empty)
    }

    fn answer(&self, query: &str) -> Option<Item> {
        let answer = self
            .calculator
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .evaluate(query)?;
        Some(answer_item(query, answer))
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let text = item
            .payload
            .as_deref()
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?
            .to_owned();
        match action_id {
            "copy" => Ok(ActionOutcome::CopyText { text }.into()),
            "paste" => Ok(ActionOutcome::PasteText { text }.into()),
            _ => Err(ActionError::Unsupported {
                item: item.id.to_string(),
                action: action_id.to_owned(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_calculations_only() {
        let provider = CalculatorProvider::default();
        let item = provider.answer("1,000 + 234.5").expect("answer");
        assert_eq!(item.title, "1,234.5");
        assert_eq!(item.subtitle.as_deref(), Some("1,000 + 234.5"));
        assert_eq!(item.kind, ItemKind::Answer);
        assert_eq!(item.primary_action().map(|a| a.id.as_str()), Some("copy"));
        assert!(provider.answer("terminal").is_none());
        assert!(provider.items().is_empty());
    }

    #[test]
    fn copy_and_paste_use_the_raw_value() {
        let provider = CalculatorProvider::default();
        let item = provider.answer("1000 * 1000").expect("answer");
        assert_eq!(item.title, "1,000,000");
        assert_eq!(
            provider
                .perform(&item, "copy", &ActionContext::default())
                .expect("copy")
                .into_action(),
            Some(ActionOutcome::CopyText {
                text: "1000000".into()
            })
        );
        assert_eq!(
            provider
                .perform(&item, "paste", &ActionContext::default())
                .expect("paste")
                .into_action(),
            Some(ActionOutcome::PasteText {
                text: "1000000".into()
            })
        );
        assert!(
            provider
                .perform(&item, "delete", &ActionContext::default())
                .is_err()
        );
    }

    #[test]
    fn unit_answers_are_tagged() {
        let provider = CalculatorProvider::default();
        let item = provider.answer("5 km to m").expect("answer");
        assert_eq!(
            item.accessories,
            [Accessory::Tag {
                text: "Conversion".into()
            }]
        );
        assert_eq!(
            item.icon,
            Icon::Glyph {
                name: "ruler".into()
            }
        );
    }
}
