//! Generate Password: a form with the length and the kinds of characters.

use spellbar_core::protocol::{
    ActionSpec as Action, Checkbox, FormErrors, FormValues, FormView, TextField, View,
};
use spellbar_core::{ActionContext, ActionError, ActionOutcome, Outcome, ViewController};

use super::generate::{self, OsRandom, PasswordOptions};

const COPY: &str = "copy";
const PASTE: &str = "paste";
const LENGTH: &str = "length";
const UPPERCASE: &str = "uppercase";
const DIGITS: &str = "digits";
const SYMBOLS: &str = "symbols";
const AVOID_AMBIGUOUS: &str = "avoid-ambiguous";

/// The password form. It remembers the options of the last password while it is open.
#[derive(Debug, Default)]
pub struct PasswordForm {
    last: Option<PasswordOptions>,
}

impl PasswordForm {
    /// Reads the options from the form's values.
    ///
    /// # Errors
    ///
    /// The messages to show when the length is not a number in range.
    pub fn options(values: &FormValues) -> Result<PasswordOptions, FormErrors> {
        let length = values.text(LENGTH).unwrap_or("").trim();
        let length = match length.parse::<usize>() {
            Ok(n) if (PasswordOptions::MIN_LENGTH..=PasswordOptions::MAX_LENGTH).contains(&n) => n,
            _ => {
                return Err(FormErrors::new().with_field(
                    LENGTH,
                    format!(
                        "Enter a length from {} to {}",
                        PasswordOptions::MIN_LENGTH,
                        PasswordOptions::MAX_LENGTH
                    ),
                ));
            }
        };
        let flag = |id: &str| values.bool(id).unwrap_or(false);
        Ok(PasswordOptions {
            length,
            uppercase: flag(UPPERCASE),
            digits: flag(DIGITS),
            symbols: flag(SYMBOLS),
            avoid_ambiguous: flag(AVOID_AMBIGUOUS),
        })
    }
}

impl ViewController for PasswordForm {
    fn title(&self) -> String {
        "Generate Password".into()
    }

    fn render(&mut self, _query: &str) -> View {
        let options = self.last.unwrap_or_default();
        FormView::new(
            vec![
                TextField::new(LENGTH, "Length")
                    .with_value(options.length.to_string())
                    .with_info(format!(
                        "From {} to {} characters",
                        PasswordOptions::MIN_LENGTH,
                        PasswordOptions::MAX_LENGTH
                    ))
                    .required()
                    .text(),
                Checkbox::new(UPPERCASE, "Characters", "Upper-case letters")
                    .checked(options.uppercase)
                    .into(),
                Checkbox::new(DIGITS, "", "Digits")
                    .checked(options.digits)
                    .into(),
                Checkbox::new(SYMBOLS, "", "Symbols")
                    .checked(options.symbols)
                    .into(),
                Checkbox::new(AVOID_AMBIGUOUS, "", "Avoid look-alikes (0 O 1 l I)")
                    .checked(options.avoid_ambiguous)
                    .into(),
            ],
            vec![
                Action::new(COPY, "Copy Password").with_shortcut("mod+Enter"),
                Action::new(PASTE, "Paste Password").with_shortcut("mod+shift+Enter"),
            ],
        )
        .with_description("Lower-case letters are always included.")
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let values = context
            .form
            .as_ref()
            .ok_or_else(|| ActionError::Failed("the form sent no values".into()))?;
        let options = match Self::options(values) {
            Ok(options) => options,
            Err(errors) => return Ok(ActionOutcome::Invalid { errors }.into()),
        };
        self.last = Some(options);
        let text = generate::password(options, &mut OsRandom);
        match action_id {
            COPY => Ok(ActionOutcome::CopyText { text }.into()),
            PASTE => Ok(ActionOutcome::PasteText { text }.into()),
            other => Err(ActionError::Unsupported {
                item: String::new(),
                action: other.into(),
            }),
        }
    }
}
